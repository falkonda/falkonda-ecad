//! What lies between the app and the window that shows it: does what the app asks for, such as
//! dialogs and the clipboard, and draws its frames. The app's own window (`window.rs`) uses it, and
//! so does a program that shows a board in one of its tabs.

use crate::app::{App, Request, Wake};
use crate::film;
use crate::gpu::Stage;
use crate::input::{self, Event, Key};
use crate::kept::Kept;
pub use crate::mini::picture;
use crate::prefs::{self, Card};
use crate::recent;
use crate::rescue::Rescue;
use crate::start;
use crate::theme::Shade;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key as Pressed, ModifiersState, NamedKey};
use winit::window::Window;

/// Sent to the desk from other threads. The window only passes it on, to [`Desk::hear`].
pub enum Call {
    Redraw,
    Open(PathBuf),
    Parts(Vec<PathBuf>),
    Create(PathBuf),
    SaveScript(PathBuf),
    SavePack(PathBuf),
    SaveOrder(PathBuf),
    SaveTable(PathBuf),
    Cards(Vec<Card>),
}

/// Brings a call to the thread of the window. May be used from any thread.
pub type Mail = Arc<dyn Fn(Call) + Send + Sync>;

/// What only the window itself can do.
#[derive(Clone, PartialEq, Debug)]
pub enum Wish {
    Title(String),
    /// The app is done, and nothing would be lost.
    Close,
    /// Only from an app inside another program: shows that program's own start.
    Home,
    /// Only from an app inside another program: shows what it says about its new versions.
    Newer,
    /// Only from an app inside another program: that program is to have these colours too.
    Shade(Shade),
    /// Only from an app inside another program: opens a design beside this one.
    Beside(Beside),
}

/// A design to be opened in a tab of its own.
#[derive(Clone, PartialEq, Debug)]
pub struct Beside {
    pub path: PathBuf,
    /// It was made just now, so the guide says how to begin.
    pub is_new: bool,
}

/// What the desk stands in. Tests have neither.
#[derive(Clone, Default)]
pub struct Around {
    /// Dialogs belong to this window.
    pub window: Option<Arc<Window>>,
    /// For looking for the other graphics cards.
    pub instance: Option<wgpu::Instance>,
    /// The graphics card that draws the window.
    pub card: Option<Card>,
}

pub struct Desk {
    pub app: App,
    /// Draws the app. A program with several of them makes it when one is first shown, and anew for
    /// another graphics card.
    pub stage: Option<Stage>,
    around: Around,
    mail: Mail,
    /// Events since the last frame.
    events: Vec<Event>,
    choosing: bool,
    /// Stays open, as on Linux the text is gone with it.
    clipboard: Option<arboard::Clipboard>,
    /// Nothing would be lost, so nothing has to be kept for the next start.
    closing: bool,
    /// Another version of this program opens once this one is closed, with this file. Whether it is the
    /// one before.
    after: Option<(Option<PathBuf>, bool)>,
    /// There was a picture.
    shown: bool,
    /// Work in the background has sent something. The app reads that after it has laid out what is
    /// shown, so only the picture after the next one has it.
    heard: bool,
}

fn script_dialog(dialog: rfd::AsyncFileDialog, folder: Option<PathBuf>) -> rfd::AsyncFileDialog {
    let dialog = dialog.add_filter("Script", &["kern"]);
    match folder {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    }
}

pub(crate) fn card_of(adapter: &wgpu::Adapter, draws: bool) -> Card {
    let info = adapter.get_info();
    let software = info.device_type == wgpu::DeviceType::Cpu;
    Card { name: info.name, software, draws }
}

/// Opens a file, or a folder in the file manager of the system.
fn open_another() -> std::io::Result<()> {
    let mut child = start::another()?.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn show_folder(folder: &Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(program).arg(folder).spawn()?;
    // Nobody else waits for it to end.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Whether a program ended before everything was saved, and nobody was asked about it yet.
pub fn has_lost_work() -> bool {
    let folder = recent::own_file("unsaved", "XDG_STATE_HOME", ".local/state");
    folder.is_some_and(|f| crate::rescue::has_lost(&f))
}

impl Desk {
    /// The app with everything that this computer keeps for it: preferences, recent boards, parts.
    pub fn new(size: [u32; 2], scale: f64, around: Around, mail: Mail) -> Desk {
        let post = mail.clone();
        let wake: Wake = Arc::new(move || post(Call::Redraw));
        let mut app = App::new(size, scale, wake);
        app.recent = recent::load();
        app.depth.folder = crate::space::models_folder();
        app.color_places = crate::colors::Places::here();
        app.set_prefs(prefs::load());
        app.collection = Some(ecad_collection::ADDRESS.to_owned());
        film::ask_system(app.wants_calm.clone());
        app.kept = Kept::load();
        if let Some(file) = recent::own_file("scripts.json", "XDG_STATE_HOME", ".local/state") {
            app.scripts.load(file);
        }
        app.home = ecad_finish::home();
        app.aide.folder = ecad_link::folder();
        app.aide.server = crate::aide::server();
        app.aide.home = std::env::home_dir();
        app.store = ecad_earlier::Store::here();
        app.rescue = recent::own_file("unsaved", "XDG_STATE_HOME", ".local/state")
            .and_then(|folder| Rescue::new(&folder).ok());
        Desk::with(app, around, mail)
    }

    /// An app that was set up elsewhere.
    pub fn with(app: App, around: Around, mail: Mail) -> Desk {
        Desk {
            app,
            stage: None,
            around,
            mail,
            events: Vec::new(),
            choosing: false,
            clipboard: None,
            closing: false,
            after: None,
            shown: false,
            heard: false,
        }
    }

    /// Looks for new versions of this program from now on, if it was installed. Not for an app inside
    /// another program, which does that itself.
    pub fn renew(&mut self) {
        let post = self.mail.clone();
        let wake = Arc::new(move || post(Call::Redraw));
        self.app.renewal = crate::newer::begin(self.app.prefs.renew, wake);
        if let Some(words) = self.app.renewal.as_ref().and_then(|r| r.greeting()) {
            self.app.tell(words, false);
        }
    }

    /// Lets commands show files in this window from now on. Not for an app inside another program,
    /// which has a door of its own for that.
    pub fn open_house(&mut self) {
        let post = self.mail.clone();
        self.app.open_house(Arc::new(move || post(Call::Redraw)));
    }

    /// Something for the next [`Desk::turn`].
    pub fn push(&mut self, event: Event) {
        self.events.push(event);
    }

    /// Takes what another thread sent. The window has to be drawn again after it.
    pub fn hear(&mut self, call: Call) {
        match call {
            Call::Redraw => self.heard = true,
            Call::Open(path) => {
                self.choosing = false;
                if !path.as_os_str().is_empty() {
                    self.events.push(Event::File(path));
                }
            }
            Call::Parts(files) => {
                self.choosing = false;
                self.events.extend(files.into_iter().map(Event::File));
            }
            Call::Create(path) => {
                self.choosing = false;
                self.events.push(Event::Create(path));
            }
            Call::SaveScript(path) => {
                self.choosing = false;
                self.events.push(Event::SaveScript(path));
            }
            Call::SavePack(path) => {
                self.choosing = false;
                self.events.push(Event::SavePack(path));
            }
            Call::SaveOrder(path) => {
                self.choosing = false;
                self.events.push(Event::SaveOrder(path));
            }
            Call::SaveTable(path) => {
                self.choosing = false;
                self.events.push(Event::SaveTable(path));
            }
            Call::Cards(cards) => self.events.push(Event::Cards(cards)),
        }
    }

    /// Lets the app work on all events up to `now`, in seconds, and does what it asks for. Gives
    /// what is left for the window.
    pub fn turn(&mut self, now: f64) -> Vec<Wish> {
        if let Some(file) = self.app.look_at_house() {
            self.events.push(Event::File(file));
        }
        self.app.update(self.events.drain(..), now);
        let mut wishes = Vec::new();
        for r in std::mem::take(&mut self.app.requests) {
            match r {
                Request::Title(name) => wishes.push(Wish::Title(name)),
                Request::Shade(shade) => wishes.push(Wish::Shade(shade)),
                Request::Home => wishes.push(Wish::Home),
                Request::Newer => wishes.push(Wish::Newer),
                Request::Restart { file, back } => {
                    self.closing = true;
                    self.after = Some((file, back));
                    wishes.push(Wish::Close);
                }
                Request::Beside(design) => wishes.push(Wish::Beside(design)),
                Request::Recent => recent::save(&self.app.recent),
                Request::Forget(path) => recent::forget(&path),
                Request::Prefs => prefs::save(&self.app.prefs),
                Request::FindCards => self.find_cards(),
                Request::Show(folder) => {
                    if let Err(e) = show_folder(&folder) {
                        self.app.tell(format!("This cannot be shown: {e}"), true);
                    }
                }
                Request::Keep => self.app.kept.save(),
                Request::ChooseFile => self.choose(),
                Request::ChooseBoard(folder) => {
                    let dialog = rfd::AsyncFileDialog::new()
                        .set_title("Another board of the product")
                        .add_filter("Projects of KiCad", &["kicad_pro", "kicad_pcb", "kicad_sch"]);
                    let dialog = match folder {
                        Some(folder) => dialog.set_directory(folder),
                        None => dialog,
                    };
                    self.ask(dialog, None);
                }
                Request::ChooseProgram(folder) => {
                    let dialog = rfd::AsyncFileDialog::new()
                        .set_title("The program of the processor")
                        .add_filter(
                            "Programs",
                            &["hex", "elf", "bin", "uf2", "ihex", "py", "HEX", "ELF", "BIN", "UF2"],
                        );
                    let dialog = match folder {
                        Some(folder) => dialog.set_directory(folder),
                        None => dialog,
                    };
                    self.ask(dialog, None);
                }
                Request::ChooseDrawing(folder) => {
                    let dialog = rfd::AsyncFileDialog::new()
                        .set_title("A drawing of the case or the board")
                        .add_filter("DXF drawings", &["dxf", "DXF"]);
                    let dialog = match folder {
                        Some(folder) => dialog.set_directory(folder),
                        None => dialog,
                    };
                    self.ask(dialog, None);
                }
                Request::ChooseMeasured(folder) => {
                    let dialog = rfd::AsyncFileDialog::new()
                        .set_title("A file of a network analyzer")
                        .add_filter(
                            "Touchstone",
                            &["s1p", "s2p", "s4p", "ts", "S1P", "S2P", "S4P"],
                        );
                    let dialog = match folder {
                        Some(folder) => dialog.set_directory(folder),
                        None => dialog,
                    };
                    self.ask(dialog, None);
                }
                Request::ChooseColors => {
                    let dialog = rfd::AsyncFileDialog::new()
                        .set_title("A colour file of KiCad")
                        .add_filter("Colour files", &["json", "JSON"]);
                    self.ask(dialog, None);
                }
                Request::ChooseScript(folder) => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("Open a script");
                    self.ask(script_dialog(dialog, folder), None);
                }
                Request::ChooseParts => self.choose_parts(),
                Request::ChooseFolder => self.choose_folder(),
                Request::NameScript(folder, name) => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("Save the script");
                    let dialog = dialog.set_file_name(format!("{name}.kern"));
                    self.ask(script_dialog(dialog, folder), Some(Call::SaveScript));
                }
                Request::NamePack(name) => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("Save the pack of parts");
                    let dialog = dialog.set_file_name(format!("{name}.pack"));
                    let dialog = dialog.add_filter("Pack of parts", &["pack"]);
                    self.ask(dialog, Some(Call::SavePack));
                }
                Request::ChooseShopList => {
                    let all = ["csv", "tsv", "xls", "xlsx", "ods", "CSV", "XLS", "XLSX"];
                    let dialog = rfd::AsyncFileDialog::new().set_title("The list that a shop gave you");
                    self.ask(dialog.add_filter("Tables", &all), None);
                }
                Request::NameOrder(name) => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("Save the list to order by");
                    let dialog = dialog.set_file_name(format!("{name}-order.csv"));
                    self.ask(dialog.add_filter("Tables", &["csv"]), Some(Call::SaveOrder));
                }
                Request::ChooseTable => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("A table of parts");
                    self.ask(dialog.add_filter("Tables", &["csv", "tsv", "CSV", "TSV"]), None);
                }
                Request::ChooseOther => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("The design to compare with");
                    self.ask(dialog.add_filter("Boards and schematics", &["kicad_pcb", "kicad_sch"]), None);
                }
                Request::NameTable(name) => {
                    let dialog = rfd::AsyncFileDialog::new().set_title("Save the table of parts");
                    let dialog = dialog.set_file_name(format!("{name}-parts.csv"));
                    self.ask(dialog.add_filter("Tables", &["csv"]), Some(Call::SaveTable));
                }
                Request::KeepScripts => self.app.scripts.keep(),
                Request::NameProject => self.name_project(),
                Request::Close => {
                    self.closing = true;
                    wishes.push(Wish::Close);
                }
                Request::Window => {
                    if let Err(e) = open_another() {
                        self.app.tell(format!("No other window can be opened: {e}"), true);
                    }
                }
                Request::Copy(text) => {
                    if let Some(clipboard) = self.clipboard() {
                        let _ = clipboard.set_text(text);
                    }
                }
                Request::Paste => {
                    // Nothing there, or a picture: the app says that it cannot be pasted.
                    let text = self.clipboard().and_then(|c| c.get_text().ok()).unwrap_or_default();
                    self.events.push(Event::Paste(text));
                    self.heard = true;
                }
            }
        }
        wishes
    }

    /// Draws the app as it is after the last [`Desk::turn`]. Gives `true` if another picture should
    /// follow at once. Without a stage nothing is drawn.
    pub fn draw(&mut self, output: &wgpu::TextureView) -> bool {
        if !std::mem::replace(&mut self.shown, true)
            && let Some(renewal) = &self.app.renewal
        {
            renewal.shown();
        }
        let more = self.stage.as_mut().is_some_and(|s| self.app.draw(s, output));
        more | std::mem::take(&mut self.heard)
    }

    /// The program ends, or the app goes from it. Work that is not saved stays for the next start,
    /// unless the app was asked before with [`App::leave`].
    pub fn end(&mut self) {
        self.app.scripts.keep();
        let is_done = self.closing || self.app.requests.contains(&Request::Close);
        if is_done && let Some(rescue) = self.app.rescue.take() {
            rescue.end();
        }
        // The installer of Windows opens the new version itself.
        if let (Some((file, back)), Some(renewal)) = (self.after.take(), &self.app.renewal)
            && (back || renewal.place.way != ecad_renew::Way::Setup)
        {
            let file: Vec<_> = file.iter().map(|f| f.as_os_str()).collect();
            if let Err(e) = renewal.place.open(&file) {
                start::report(&format!("The other version could not be opened: {e}"));
            }
        }
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    /// Puts a dialog in front of the window.
    fn over_window(&self, dialog: rfd::AsyncFileDialog) -> rfd::AsyncFileDialog {
        match &self.around.window {
            Some(window) => dialog.set_parent(window),
            None => dialog,
        }
    }

    /// Looks for the graphics cards of the computer, which can take a moment.
    fn find_cards(&self) {
        let Around { instance: Some(instance), card, .. } = self.around.clone() else { return };
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            let all = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
            let mut cards: Vec<Card> = card.into_iter().collect();
            for card in all.iter().map(|a| card_of(a, false)) {
                // The same card is found once for each way to talk to it.
                if !cards.iter().any(|c| c.name == card.name) {
                    cards.push(card);
                }
            }
            mail(Call::Cards(cards));
        });
    }

    /// Asks for a file. The window goes on meanwhile.
    fn choose(&mut self) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let ours = ["kicad_pro", "kicad_pcb", "kicad_sch", "pro", "sch", ecad_product::ENDING].map(str::to_owned);
        // Some systems tell large and small letters apart.
        let others = ecad_formats::ENDINGS
            .iter()
            .flat_map(|e| [(*e).to_owned(), e.to_lowercase(), e.to_uppercase()]);
        let all: Vec<String> = ours.iter().cloned().chain(others).collect();
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title("Open a design")
            .add_filter("Designs of KiCad and other programs", &all)
            .add_filter("KiCad project, board or schematic", &ours);
        if let Some(dir) = self.app.doc.as_ref().and_then(|d| d.path.parent()) {
            dialog = dialog.set_directory(dir);
        }
        let answer = self.over_window(dialog).pick_file();
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            let call = match pollster::block_on(answer) {
                Some(file) => Call::Open(file.path().to_owned()),
                None => Call::Open(PathBuf::new()),
            };
            mail(call);
        });
    }

    /// Asks for a folder with designs of another program.
    fn choose_folder(&mut self) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("A folder with designs and libraries of another program");
        let answer = self.over_window(dialog).pick_folder();
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            let folder = pollster::block_on(answer).map(|f| f.path().to_owned());
            mail(Call::Open(folder.unwrap_or_default()));
        });
    }

    /// Asks for files with parts.
    fn choose_parts(&mut self) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        // Some systems tell large and small letters apart.
        let all = crate::add_parts::ENDINGS.iter();
        let all: Vec<String> =
            all.flat_map(|e| [(*e).to_owned(), e.to_lowercase(), e.to_uppercase()]).collect();
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Add downloaded parts")
            .add_filter("Zips of part sites, libraries, symbols and footprints", &all);
        let answer = self.over_window(dialog).pick_files();
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            let files = pollster::block_on(answer).unwrap_or_default();
            let files = files.iter().map(|f| f.path().to_owned()).collect();
            mail(Call::Parts(files));
        });
    }

    /// Asks for a script, or for a file to save one in.
    fn ask(&mut self, dialog: rfd::AsyncFileDialog, save: Option<fn(PathBuf) -> Call>) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let dialog = self.over_window(dialog);
        let mail = self.mail.clone();
        let answer: std::pin::Pin<Box<dyn Future<Output = _> + Send>> = if save.is_some() {
            Box::pin(dialog.save_file())
        } else {
            Box::pin(dialog.pick_file())
        };
        std::thread::spawn(move || {
            let file = pollster::block_on(answer).map(|f| f.path().to_owned());
            let call = match (file, save) {
                (Some(file), Some(save)) => save(file),
                (file, _) => Call::Open(file.unwrap_or_default()),
            };
            mail(call);
        });
    }

    /// Asks for the name and place of a new project.
    fn name_project(&mut self) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let mut dialog =
            rfd::AsyncFileDialog::new().set_title("Name the new project").set_file_name("project");
        // Next to the folder of the project that is open.
        let folder = self.app.doc.as_ref().and_then(|d| d.path.parent()?.parent());
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        let answer = self.over_window(dialog).save_file();
        let mail = self.mail.clone();
        std::thread::spawn(move || {
            let call = match pollster::block_on(answer) {
                Some(file) => Call::Create(file.path().to_owned()),
                None => Call::Open(PathBuf::new()),
            };
            mail(call);
        });
    }
}

pub fn translate(event: WindowEvent) -> Option<Event> {
    Some(match event {
        WindowEvent::CursorMoved { position, .. } => Event::Pointer([position.x, position.y]),
        WindowEvent::CursorLeft { .. } => Event::PointerLeft,
        WindowEvent::MouseInput { state, button, .. } => {
            let button = match button {
                MouseButton::Left => input::Button::Left,
                MouseButton::Middle => input::Button::Middle,
                MouseButton::Right => input::Button::Right,
                _ => return None,
            };
            match state {
                ElementState::Pressed => Event::Press(button),
                ElementState::Released => Event::Release(button),
            }
        }
        WindowEvent::MouseWheel { delta, .. } => match delta {
            MouseScrollDelta::LineDelta(_, y) => Event::Wheel(y as f64),
            MouseScrollDelta::PixelDelta(by) => Event::Scroll([by.x, by.y]),
        },
        WindowEvent::PinchGesture { delta, .. } => Event::Pinch(1.0 + delta),
        WindowEvent::ModifiersChanged(m) => Event::Mods(mods(m.state())),
        WindowEvent::ScaleFactorChanged { scale_factor, .. } => Event::Scale(scale_factor),
        WindowEvent::HoveredFile(_) => Event::FileOver(true),
        WindowEvent::HoveredFileCancelled => Event::FileOver(false),
        WindowEvent::DroppedFile(path) => Event::File(path),
        WindowEvent::Focused(false) => Event::LostFocus,
        _ => return None,
    })
}

pub fn mods(m: ModifiersState) -> input::Mods {
    let command = if cfg!(target_os = "macos") { m.super_key() } else { m.control_key() };
    input::Mods { command, shift: m.shift_key(), alt: m.alt_key() }
}

pub fn key(key: &Pressed) -> Option<Key> {
    Some(match key {
        Pressed::Character(c) => Key::Letter(c.chars().next()?.to_lowercase().next()?),
        Pressed::Named(n) => match n {
            NamedKey::Escape => Key::Escape,
            NamedKey::Enter => Key::Enter,
            NamedKey::Tab => Key::Tab,
            NamedKey::Space => Key::Space,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::F1 => Key::F(1),
            NamedKey::F2 => Key::F(2),
            NamedKey::F3 => Key::F(3),
            NamedKey::F4 => Key::F(4),
            NamedKey::F5 => Key::F(5),
            NamedKey::F6 => Key::F(6),
            NamedKey::F7 => Key::F(7),
            NamedKey::F8 => Key::F(8),
            NamedKey::F9 => Key::F(9),
            NamedKey::F10 => Key::F(10),
            NamedKey::F11 => Key::F(11),
            NamedKey::F12 => Key::F(12),
            _ => return None,
        },
        _ => return None,
    })
}
