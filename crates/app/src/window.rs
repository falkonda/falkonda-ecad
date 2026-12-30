//! The real window: passes on what the system says, and shows the frames.

use crate::app::Request;
use crate::desk::{self, Around, Call, Desk, Mail, Wish};
use crate::gpu::Stage;
use crate::input::{self, Event};
use crate::looking::Looking;
use crate::question::Next;
use crate::start;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{CursorIcon, Window, WindowId};

pub type Error = Box<dyn std::error::Error>;

/// Opens the window and stays until it is closed.
pub fn run(file: Option<PathBuf>, looks_only: bool) -> Result<(), Error> {
    let events = EventLoop::<Call>::with_user_event().build()?;
    let mut shell = Shell {
        proxy: events.create_proxy(),
        display: events.owned_display_handle(),
        file,
        looks_only,
        started: Instant::now(),
        open: None,
        failed: None,
    };
    events.run_app(&mut shell)?;
    match shell.failed {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

struct Shell {
    proxy: EventLoopProxy<Call>,
    display: winit::event_loop::OwnedDisplayHandle,
    file: Option<PathBuf>,
    looks_only: bool,
    started: Instant,
    open: Option<Open>,
    failed: Option<Error>,
}

struct Open {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    desk: Desk,
    /// The app is done, and nothing would be lost.
    closing: bool,
    /// There was a picture.
    shown: bool,
}

impl Shell {
    fn create(&self, on: &ActiveEventLoop) -> Result<Open, Error> {
        let look = Window::default_attributes()
            .with_title(crate::NAME)
            .with_inner_size(LogicalSize::new(1440.0, 900.0))
            .with_min_inner_size(LogicalSize::new(720.0, 480.0));
        // The desktop finds the entry of the menu by this name, and with it the icon.
        #[cfg(target_os = "linux")]
        let look = {
            use winit::platform::{wayland, x11};
            let look = wayland::WindowAttributesExtWayland::with_name(look, "ecad-app", "");
            x11::WindowAttributesExtX11::with_name(look, "ecad-app", "ecad-app")
        };
        #[cfg(windows)]
        let look = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            let icon = |size| {
                let size = winit::dpi::PhysicalSize::new(size, size);
                winit::window::Icon::from_resource(crate::windows::ICON, Some(size)).ok()
            };
            // Windows lets a window be larger than the screen, as that of many laptops is.
            let is_small = on.primary_monitor().is_some_and(|m| {
                let room = m.size().to_logical::<f64>(m.scale_factor());
                room.width < 1700.0 || room.height < 1100.0
            });
            look.with_window_icon(icon(32)).with_taskbar_icon(icon(256)).with_maximized(is_small)
        };
        let window = Arc::new(on.create_window(look)?);
        let size = window.inner_size();
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle_from_env(
                Box::new(self.display.clone()),
            ));
        let surface = instance.create_surface(window.clone())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: match start::wants_small_card() {
                true => wgpu::PowerPreference::LowPower,
                false => wgpu::PowerPreference::HighPerformance,
            },
            compatible_surface: Some(&surface),
            ..Default::default()
        }))?;
        let info = adapter.get_info();
        start::note(&format!("{} with {:?}, driver {}", info.name, info.backend, info.driver_info));
        let (device, queue) = pollster::block_on(ecad_render::open(&adapter))?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("this graphics card cannot draw in a window")?;
        // Colours are mixed as they are on screen, so the window must not convert them.
        let formats = surface.get_capabilities(&adapter).formats;
        if let Some(plain) = formats.iter().find(|f| {
            matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm)
        }) {
            config.format = *plain;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 1;
        surface.configure(&device, &config);

        let stage = Stage::new(device.clone(), queue.clone(), config.format);
        let proxy = self.proxy.clone();
        let mail: Mail = Arc::new(move |call| {
            let _ = proxy.send_event(call);
        });
        let around = Around {
            window: Some(window.clone()),
            instance: Some(instance),
            card: Some(desk::card_of(&adapter, true)),
        };
        let size = [config.width, config.height];
        let mut desk = Desk::new(size, window.scale_factor(), around, mail);
        desk.stage = Some(stage);
        desk.renew();
        desk.open_house();
        if self.looks_only {
            desk.app.looking = Looking::Chosen;
        }
        if let Some(file) = &self.file {
            desk.app.open(file.clone());
        }
        Ok(Open { window, surface, config, device, queue, desk, closing: false, shown: false })
    }
}

impl Open {
    fn frame(&mut self, now: f64) -> Option<f64> {
        use wgpu::CurrentSurfaceTexture as Got;
        for wish in self.desk.turn(now) {
            match wish {
                Wish::Title(name) => self.window.set_title(&format!("{name} - {}", crate::NAME)),
                Wish::Close => self.closing = true,
                // Only an app inside another program asks for these.
                Wish::Home | Wish::Newer | Wish::Beside(_) | Wish::Shade(_) => {}
            }
        }
        let texture = match self.surface.get_current_texture() {
            Got::Success(t) | Got::Suboptimal(t) => t,
            Got::Outdated | Got::Lost => {
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return None;
            }
            // Busy: what has changed must still be shown.
            Got::Timeout => {
                self.window.request_redraw();
                return None;
            }
            // Hidden: the system asks again when there is something to see.
            _ => return None,
        };
        let more = self.desk.draw(&texture.texture.create_view(&Default::default()));
        self.window.pre_present_notify();
        self.queue.present(texture);
        if !std::mem::replace(&mut self.shown, true) {
            start::shown();
        }
        self.window.set_cursor(match self.desk.app.ui.cursor {
            input::Cursor::Arrow => CursorIcon::Default,
            input::Cursor::Hand => CursorIcon::Pointer,
            input::Cursor::Grabbing => CursorIcon::Grabbing,
            input::Cursor::Cross => CursorIcon::Crosshair,
            input::Cursor::Text => CursorIcon::Text,
        });
        if more {
            self.window.request_redraw();
        }
        self.desk.app.next_change()
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        (self.config.width, self.config.height) = (width, height);
        self.surface.configure(&self.device, &self.config);
        self.desk.push(Event::Resize([width, height]));
    }
}

impl ApplicationHandler<Call> for Shell {
    fn resumed(&mut self, on: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match self.create(on) {
            Ok(open) => {
                open.window.request_redraw();
                self.open = Some(open);
            }
            Err(e) => {
                self.failed = Some(e);
                on.exit();
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(open) = &mut self.open {
            open.desk.end();
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, call: Call) {
        let Some(open) = &mut self.open else { return };
        open.desk.hear(call);
        open.window.request_redraw();
    }

    fn new_events(&mut self, on: &ActiveEventLoop, cause: winit::event::StartCause) {
        if let winit::event::StartCause::ResumeTimeReached { .. } = cause {
            on.set_control_flow(ControlFlow::Wait);
            if let Some(open) = &self.open {
                open.window.request_redraw();
            }
        }
    }

    fn window_event(&mut self, on: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        match event {
            WindowEvent::CloseRequested => {
                open.desk.app.leave(Next::Close);
                // Without a question the window closes at once, even if it is hidden.
                if open.desk.app.requests.contains(&Request::Close) {
                    return on.exit();
                }
            }
            WindowEvent::RedrawRequested => {
                let now = self.started.elapsed().as_secs_f64();
                let next = open.frame(now);
                if open.closing {
                    return on.exit();
                }
                on.set_control_flow(match next {
                    Some(s) => ControlFlow::WaitUntil(Instant::now() + Duration::from_secs_f64(s)),
                    None => ControlFlow::Wait,
                });
                return;
            }
            WindowEvent::Resized(size) => open.resize(size.width, size.height),
            WindowEvent::KeyboardInput { event, .. } => {
                let key = desk::key(&event.logical_key);
                if event.state == ElementState::Released {
                    if let Some(key) = key {
                        open.desk.push(Event::KeyUp(key));
                    }
                } else {
                    if let Some(key) = key {
                        open.desk.push(Event::Key(key));
                    }
                    let text = event.text.filter(|t| !t.chars().any(char::is_control));
                    if let Some(text) = text {
                        open.desk.push(Event::Text(text.to_string()));
                    }
                }
            }
            other => match desk::translate(other) {
                Some(e) => open.desk.push(e),
                None => return,
            },
        }
        open.window.request_redraw();
    }
}
