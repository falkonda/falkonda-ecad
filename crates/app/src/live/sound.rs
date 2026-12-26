//! The sound of a running board: how loud this computer plays it, and what each loudspeaker and buzzer
//! does, in the list and as waves beside it on the board.

use super::Live;
use super::list::{GAP, List, SLOW, hertz, head, note};
use super::run::Order;
use crate::app::App;
use crate::document::Document;
use crate::icons::Icon;
use crate::theme;
use crate::ui::{Area, Side, Ui, text};
use ecad_board::Layer;

/// Waves beside a loudspeaker, and how far the outer one is, in points.
const WAVES: usize = 3;
const FAR: f32 = 16.0;
/// Half the angle that a wave covers, and the pieces that it is drawn in.
const WIDE: f32 = 0.75;
const PIECES: usize = 6;

/// Draws waves that go to the right from a point, as many as it is loud. The others are only lines if
/// `all` is set.
fn waves(ui: &mut Ui, [x, y]: [f32; 2], far: f32, loud: f32, all: bool) {
    let lit = (loud * WAVES as f32).ceil() as usize;
    for k in 0..WAVES {
        let color = match k < lit {
            true => theme::TEXT,
            false if all => theme::CONTROL,
            false => continue,
        };
        let r = far * (k + 1) as f32 / WAVES as f32;
        let at = |i: usize| {
            let (sin, cos) = (WIDE * (2.0 * i as f32 / PIECES as f32 - 1.0)).sin_cos();
            [x + r * cos, y + r * sin]
        };
        (0..PIECES).for_each(|i| ui.line(at(i), at(i + 1), 1.6, color));
    }
}

impl Live {
    pub(super) fn sounds(&mut self, ui: &mut Ui, doc: &Document, at: Area, y: &mut f32) {
        let sounds = self.shown.sounds.clone();
        if sounds.is_empty() {
            return;
        }
        head(ui, at, y, "Sound");
        let mut row = Area::new(at.x, *y, at.w, theme::BUTTON).inset(14.0, 0.0);
        *y += theme::BUTTON;
        let is_silent = self.volume == 0.0;
        let button = row.cut_left(theme::BUTTON);
        self.mark(ui, "silent".to_owned(), button);
        let icon = if is_silent { Icon::Silent } else { Icon::Sound };
        let mut new = self.volume;
        if ui.icon_button("silent", button, icon, false) {
            new = if is_silent { self.louder } else { 0.0 };
        }
        row.cut_left(8.0);
        let words = if is_silent { "Silent".to_owned() } else { format!("{:.0} %", 100.0 * self.volume) };
        ui.text(row.cut_right(52.0), Side::Right, &words, text(theme::SMALL, theme::TEXT));
        self.mark(ui, "volume".to_owned(), row);
        if let Some(to) = ui.slider("volume", row, self.volume) {
            new = to;
        }
        if new != self.volume {
            self.volume = new;
            if new > 0.0 {
                self.louder = new;
            }
            self.send(Order::Volume(new));
        }
        *y += GAP;
        if let Some(why) = self.shown.mute.clone() {
            note(ui, at, y, &format!("This computer doesn't play it: {why}."));
        } else if self.shown.speed < SLOW && self.pace > 0.0 || self.pace > 0.0 && self.pace < 1.0 {
            note(ui, at, y, "The board runs slower than a real one, so all sounds are lower.");
        }
        for s in sounds.iter().take(self.few(List::Sounds, sounds.len())) {
            let mut row = Area::new(at.x, *y, at.w, theme::ROW).inset(14.0, 0.0);
            *y += theme::ROW;
            let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
            let sign = row.cut_left(24.0);
            waves(ui, [sign.x, sign.y + sign.h / 2.0], 14.0, s.loud, true);
            let does = match s.hertz {
                _ if s.loud == 0.0 => "Silent".to_owned(),
                // In music it changes too quickly to be read.
                Some(tone) if s.name == "Buzzer" => hertz(tone),
                _ => "Plays".to_owned(),
            };
            ui.text(row.cut_right(84.0), Side::Right, &does, body.semibold());
            let used = ui.text(row, Side::Left, doc.board.footprints[s.part as usize].reference(), body);
            row.cut_left(used + 8.0);
            ui.text(row, Side::Left, s.name, small);
        }
        self.rest(ui, at, y, List::Sounds, sounds.len());
    }
}

impl App {
    /// Draws waves beside what sounds.
    pub(super) fn draw_sounds(&mut self, doc: &Document, live: &Live, design: Area) {
        for s in live.shown.sounds.iter().filter(|s| s.loud > 0.0) {
            let Some(footprint) = doc.board.footprints.get(s.part as usize) else { continue };
            if (footprint.side == Layer::B_CU) != self.camera.flipped() {
                continue;
            }
            let body = self.on_screen(doc.body(s.part));
            // Seen also where the part is at the edge of the window.
            let x = (body.right() + 1.0).min(design.right() - FAR - 2.0);
            let at = [x, body.y + body.h / 2.0];
            self.ui.clipped(design, |ui| waves(ui, at, FAR, s.loud, false));
        }
    }
}
