//! How the window is divided. The panels sit at its edges and the design has all the rest. Nothing
//! lies over the design but what belongs to a place on it, and windows that ask for something.

use crate::app::App;
use crate::theme;
use crate::ui::Area;

pub(crate) const BAR: f32 = 40.0;
/// The jobs in their order.
pub(crate) const JOBS: f32 = 36.0;
pub(crate) const FOOT: f32 = 26.0;
/// What is selected, on the right, and what the board is made of, on the left.
pub(crate) const SIDE: f32 = 280.0;
pub(crate) const LEFT: f32 = 232.0;
const CHECKS: f32 = 300.0;
/// Icons only: what each one does stands beside it as soon as one points at it.
const TOOLS: f32 = 44.0;
/// The copper layers in a row below the board.
const TABS: f32 = 28.0;
/// From this width on the jobs have room in the bar.
const ONE_ROW: f32 = 1160.0;
/// From this width on both panels have room, and from the other one a list between them too.
const TWO_SIDES: f32 = 1080.0;
const THREE: f32 = 1360.0;
/// Between panels, where the ground is seen.
pub(crate) const SEAM: f32 = 1.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rooms {
    pub bar: Area,
    /// The jobs from the schematic to the files, below it.
    pub jobs: Area,
    pub tools: Area,
    /// Layers, or sheets and parts. Without room for it they are on top in `side`.
    pub left: Area,
    /// The copper layers below the board.
    pub tabs: Area,
    /// The list of mistakes, or what the board does under power, or while it runs.
    pub checks: Area,
    pub side: Area,
    /// What the circuit does, below its pages.
    pub plots: Area,
    /// What to do next, above the foot.
    pub prompt: Area,
    pub foot: Area,
    /// What is left for the design.
    pub design: Area,
}

impl App {
    pub(crate) fn rooms(&self, window: Area) -> Rooms {
        let mut rest = window;
        let bar = rest.cut_top(BAR);
        rest.cut_top(SEAM);
        let mut jobs = Area::default();
        if self.panels && !self.has_jobs_in_bar(window) {
            jobs = rest.cut_top(JOBS);
            rest.cut_top(SEAM);
        }
        let foot = rest.cut_bottom(FOOT);
        rest.cut_bottom(SEAM);
        let (mut tools, mut side, mut prompt) = <(Area, Area, Area)>::default();
        let (mut left, mut tabs) = <(Area, Area)>::default();
        let is_beside = self.shows_checks() || self.shows_power() || self.shows_switch_on() || self.shows_signals();
        let is_beside =
            is_beside || self.shows_live() || self.shows_analyzer() || self.shows_wanted();
        let is_beside = is_beside || self.shows_ruled() || self.shows_bends() || self.shows_aide() || self.shows_differs();
        if self.panels {
            side = rest.cut_right(SIDE);
            rest.cut_right(SEAM);
            if !self.in_space() && !self.looks_only() && !self.is_comparing() {
                tools = rest.cut_left(TOOLS);
                rest.cut_left(SEAM);
            }
            let least = if is_beside { THREE } else { TWO_SIDES };
            if window.w >= least && !self.is_comparing() {
                left = rest.cut_left(LEFT);
                rest.cut_left(SEAM);
            }
            // Beside other boards the next step is to pick one. A course goes on.
            let is_said = !self.is_comparing() || self.guide.run().is_some();
            if self.guide.is_open() && !self.looks_only() && is_said {
                prompt = rest.cut_bottom(self.guide.height);
                rest.cut_bottom(SEAM);
            }
        }
        let mut checks = Area::default();
        if is_beside {
            checks = rest.cut_left(CHECKS.min(rest.w * 0.6));
            rest.cut_left(SEAM);
        }
        let is_board = self.doc.as_ref().is_some_and(|d| !d.is_schematic());
        if self.panels && is_board && !self.in_space() && !self.is_comparing() {
            tabs = rest.cut_bottom(TABS);
            rest.cut_bottom(SEAM);
        }
        let mut plots = Area::default();
        if self.shows_plots() {
            plots = rest.cut_bottom(self.height_of_plots(rest.h));
            rest.cut_bottom(SEAM);
        }
        Rooms { bar, jobs, tools, left, tabs, checks, side, plots, prompt, foot, design: rest }
    }

    pub(crate) fn has_jobs_in_bar(&self, window: Area) -> bool {
        self.panels && window.w >= ONE_ROW
    }

    /// A panel at an edge, with the seams around it.
    pub(crate) fn dock(&mut self, area: Area) {
        if area.w <= 0.0 || area.h <= 0.0 {
            return;
        }
        self.ui.fill(area.inset(-SEAM, -SEAM), 0.0, theme::GROUND);
        self.ui.fill(area, 0.0, theme::PANEL);
        self.ui.covered |= self.ui.hovers(area);
    }
}
