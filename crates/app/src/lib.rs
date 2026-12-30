//! The desktop app: a window that shows a board, with its own interface drawn on the graphics
//! card.

/// The name of the app, where people see it. The command, crates and folders are called `ecad`.
pub const NAME: &str = "Falkonda";

/// The date and commit of a download, or the version of the crate.
pub const VERSION: &str = match option_env!("ECAD_BUILD") {
    Some(build) => build,
    None => env!("CARGO_PKG_VERSION"),
};

static WHOLE: std::sync::OnceLock<&str> = std::sync::OnceLock::new();

/// For a program that has this app inside and a version of its own. Call it before anything else.
pub fn part_of(version: &'static str) {
    let _ = WHOLE.set(version);
}

/// The version of the program around this one, if there is one.
fn whole() -> Option<&'static str> {
    WHOLE.get().copied()
}

/// The version as people read it. Inside another program it begins with that one's.
pub fn version() -> String {
    says_version(whole())
}

fn says_version(whole: Option<&str>) -> String {
    whole.map_or_else(|| VERSION.to_owned(), |v| format!("{v} (circuit boards {VERSION})"))
}

#[test]
fn a_program_around_this_one_is_named_first() {
    assert_eq!(says_version(None), VERSION);
    assert!(says_version(Some("7.8.9")).starts_with("7.8.9 (circuit boards "));
}

mod about;
pub mod earlier;
mod add_parts;
mod advice;
pub mod aide;
mod analyzer;
mod chart;
pub mod app;
mod around;
mod arrival;
mod aside;
mod asked;
mod auto;
mod bends;
mod beside;
mod blocks;
mod body;
mod book;
mod bring;
mod buy;
pub mod camera;
mod carry;
pub mod change;
pub mod checks;
mod clashes;
mod clip;
pub mod colors;
mod compare;
mod course;
mod create;
mod decided;
pub mod desk;
pub mod document;
mod draw_footprint;
mod draw_part;
mod drawing;
mod edges;
mod elsewhere;
mod even;
pub mod exchange;
mod explain;
pub mod facts;
mod fanout;
mod rows;
mod stroke;
mod filling;
pub mod film;
pub mod fit_case;
mod folding;
mod follow;
mod give;
pub mod gpu;
pub mod guide;
mod guide_view;
mod hand;
mod hum;
pub mod icons;
pub mod index;
mod in_case;
pub mod input;
pub mod install;
pub mod jobs;
mod joins;
mod house;
mod keep;
pub mod kept;
mod labels;
mod lane;
mod lay;
mod layers;
mod lessons;
mod line;
mod link;
pub mod live;
pub mod looking;
mod loose;
pub mod make;
mod many;
mod product;
mod pins;
mod make_part;
pub mod manual;
mod matcher;
mod matching;
mod measure;
mod mini;
mod mini_file;
mod moving;
pub mod names;
mod naming;
mod neat;
pub mod newer;
mod noise;
mod notices;
pub mod number;
pub mod origin;
mod packs;
mod page_change;
mod page_facts;
pub mod pages;
mod panels;
mod parts;
mod plain;
mod plans;
mod plot;
pub mod plots;
mod plots_view;
pub mod power;
pub mod prefs;
mod case_file;
mod print;
mod printed;
pub mod project;
mod properties;
pub mod question;
mod ready;
pub mod recent;
mod alike;
mod differs;
mod repair;
mod repeats;
mod replace;
mod table;
pub mod rescue;
mod rooms;
mod routing;
mod ruled;
pub mod scripts;
pub mod search;
pub mod settings;
mod shapes;
mod shelf;
mod signal;
mod sketch;
mod smith;
pub mod space;
mod spots;
mod stack;
mod stand_in;
pub mod switch_on;
pub mod start;
pub mod text;
pub mod theme;
mod trial;
pub mod ui;
mod unread;
pub mod update;
mod usual;
mod variants;
mod wanted;
mod welcome;
mod whole;
mod why;
pub mod window;
#[cfg(windows)]
mod windows;
