//! Pictures drawn on the processor.

use ecad_board::Board;
use ecad_geom::pt;
use ecad_render::{Paint, View, look};
use ecad_scene::{Scene, build, build_page};
use ecad_schematic::{Classes, Design, Nets};
use std::path::Path;

fn file(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name)
}

fn board(name: &str) -> Scene {
    build(&Board::parse(&std::fs::read_to_string(file(name)).unwrap()).unwrap())
}

#[test]
fn shapes_have_their_colours_and_soft_edges() {
    let text = r#"(kicad_pcb (version 20260710) (generator "x")
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (segment (start 2 5) (end 8 5) (width 2) (layer "F.Cu") (uuid "a"))
        (segment (start 5 2) (end 5 8) (width 2) (layer "F.Cu") (uuid "b"))
        (gr_poly (pts (xy 0 0) (xy 3 0) (xy 3 2.55) (xy 0 2.55)) (stroke (width 0) (type solid)) (fill yes) (layer "F.Cu") (uuid "c")))"#;
    let scene = build(&Board::parse(text).unwrap());
    // Ten pixels for a millimetre.
    let view = View { center: pt(5_000_000, 5_000_000), scale: 1e-5, flipped: false, width: 100, height: 100, thinnest: 0.0 };
    let copper = ecad_scene::Surface::Layer(ecad_board::Layer::F_CU);
    let draw = |view: &View| ecad_render::image(&scene, view, [0.0, 0.0, 0.0, 1.0], &[Paint::new(copper, [1.0, 0.0, 0.0, 0.5])]);
    let (front, back) = (draw(&view), draw(&View { flipped: true, ..view }));
    let red = |picture: &[u8], x: usize, y: usize| picture[(y * 100 + x) * 4];
    assert_eq!(red(&front, 50, 50), 128, "where two tracks cross, the colour is the same");
    assert_eq!(red(&front, 25, 50), 128);
    assert_eq!(red(&front, 25, 65), 0);
    assert_eq!(red(&front, 10, 10), 128);
    // Its lower edge goes through the middle of this row.
    assert_eq!(red(&front, 10, 25), 64);
    assert_eq!(red(&front, 10, 26), 0);
    for (x, y) in [(10, 10), (50, 50), (25, 65), (33, 41)] {
        assert_eq!(red(&back, 99 - x, y), red(&front, x, y), "{x} {y}");
    }
}


/// A board with a picture of 64 by 48 pixels in its middle, turned a little.
#[cfg(feature = "card")]
fn with_a_picture(size: f32) -> Scene {
    let pixels = (0..64 * 48u32).flat_map(|i| {
        let (x, y) = (i % 64, i / 64);
        [(x * 4) as u8, (y * 5) as u8, if (x / 8 + y / 8) % 2 == 0 { 220 } else { 30 }, 255 - (x * 2) as u8]
    });
    let picture = std::sync::Arc::new(ecad_project::Picture::of_pixels(64, 48, pixels.collect()));
    let mut scene = board("app/courses/blinker.kicad_pcb");
    scene.tiles.push(ecad_scene::Tile {
        surface: ecad_scene::Surface::Layer(ecad_board::Layer::F_SILK),
        center: [scene.bounds.min.x / 2 + scene.bounds.max.x / 2, scene.bounds.min.y / 2 + scene.bounds.max.y / 2],
        across: [size, size * 0.2],
        down: [size * -0.15, size * 0.75],
        opacity: 0.8,
        picture,
        item: 0,
    });
    scene
}
/// The card and the processor draw the same.
#[cfg(feature = "card")]
#[test]
fn as_on_the_graphics_card() {
    let (mut card, name) = match ecad_render::Renderer::headless() {
        Ok(found) => found,
        Err(e) => return eprintln!("{e}"),
    };
    let design = Design::load(&file("schematic/tests/everything.kicad_sch")).unwrap();
    let page = build_page(&design, &Classes::new(&design, &Nets::new(&design)), 0);
    let blinker = board("app/courses/blinker.kicad_pcb");
    let everything = board("scene/tests/everything.kicad_pcb");
    let (large, small) = (with_a_picture(6e6), with_a_picture(1e6));
    for (what, scene, flipped, width, thinnest) in [
        ("picture", &large, false, 1200, 0.0),
        ("picture, small", &small, true, 200, 0.0),
        ("board", &blinker, false, 1200, 0.0),
        ("back", &blinker, true, 700, 1.0),
        ("everything", &everything, false, 1600, 0.0),
        ("everything, small", &everything, false, 150, 1.0),
        ("page", &page, false, 1600, 0.0),
        ("page, small", &page, false, 300, 1.0),
    ] {
        let view = View { flipped, thinnest, ..View::fit(scene.bounds, width, width * 3 / 4) };
        let (paper, paints) = match what.starts_with("page") {
            true => (look::PAPER, look::inks(scene)),
            false => (look::BACKGROUND, look::layers(scene, flipped)),
        };
        let model = card.upload(scene);
        let there = card.image(&model, &view, paper, &paints).unwrap();
        let here = ecad_render::image(scene, &view, paper, &paints);
        assert_eq!(there.len(), here.len());
        let far = there.iter().zip(&here).map(|(a, b)| a.abs_diff(*b));
        let (off, most) = (far.clone().filter(|d| *d > 4).count(), far.max().unwrap());
        println!("{what}: {off} of {} differ by more than 4, at most by {most} ({name})", here.len());
        assert!(off * 2000 < here.len(), "{what}: {off} of {} values differ", here.len());
    }
}
