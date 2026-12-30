//! Draws all boards of a product as they stand together:
//! `cargo run --release -p ecad-render3d --example together3d -- FILE.ecad_product PICTURE.png [turn=30 tilt=50 zoom=1 size=1600x1000]`
//! and tells what is in the way.

use ecad_compute::{Choice, Compute};
use ecad_product::{Product, Whole, members};
use ecad_render3d::glam::Vec2;
use ecad_render3d::{Camera, Renderer, Show};
use ecad_together::{bodies, cables, clashes, stand};
use std::error::Error;
use std::path::Path;
use std::time::Instant;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, picture, options @ ..] = &args[..] else { return Err("FILE.ecad_product PICTURE.png [OPTION=VALUE...]".into()) };
    let value = |name: &str| options.iter().find_map(|o| o.strip_prefix(name)?.strip_prefix('='));
    let number = |name: &str, usual: f32| value(name).and_then(|v| v.parse::<f32>().ok()).unwrap_or(usual);
    let mut last = Instant::now();
    let mut step = |what: &str| {
        println!("{:8.1} ms  {what}", last.elapsed().as_secs_f64() * 1e3);
        last = Instant::now();
    };
    let path = Path::new(path);
    let product = Product::open(path)?;
    let read = members(&product, path).into_iter().map(Result::ok).collect();
    let whole = Whole::new(&product, read);
    step("read the boards");
    let compute = Compute::new(Choice::default());
    let folder = std::env::var_os("ECAD_MODELS").map(Into::into);
    let all: Vec<_> = bodies(&product, path, &mut Vec::new(), ecad_together::open, folder, &compute).into_iter().map(|b| b.map_err(|e| println!("{e}")).ok()).collect();
    step("models");
    let stood = stand(&whole, &all);
    step("places");
    let found = clashes(&whole, &all, &stood);
    step("what is in the way");
    for (b, p) in product.boards.iter().zip(&stood.places) {
        println!("{}: {p:?}", b.name);
    }
    for (l, j) in product.links.iter().zip(&stood.joints) {
        println!("{}: {j:?}", l.title());
    }
    for f in stood.findings.iter().chain(&found) {
        println!("{:?}: {}\n    {}", f.level, f.says, f.help);
    }
    let (mut renderer, name) = Renderer::headless()?;
    renderer.set_count(all.len() + 1);
    for (i, b) in all.iter().enumerate() {
        let (Some(b), Some(place)) = (b, &stood.places[i]) else { continue };
        renderer.set_board_of(i, &ecad_scene::build(&b.board), &b.space);
        renderer.set_parts_of(i, &b.space, &b.shelf);
        renderer.set_place(i, place);
    }
    let wires = cables(&whole, &stood).into_iter().flat_map(|c| c.1.pieces).collect();
    renderer.set_loose(all.len(), &ecad_solid::Solid { pieces: wires, ..Default::default() });
    step(&format!("upload to {name}"));
    let (w, h) = value("size").unwrap_or("1600x1000").split_once('x').ok_or("size=1600x1000")?;
    let size = (w.parse::<u32>()?, h.parse::<u32>()?);
    let mut camera = Camera { turn: number("turn", 25.0).to_radians(), tilt: number("tilt", 55.0).to_radians(), ..Camera::default() };
    let [min, max] = renderer.bounds();
    camera.fit(min, max, Vec2::new(size.0 as f32, size.1 as f32));
    camera.distance /= number("zoom", 1.0);
    let pixels = renderer.image(&camera, size, &Show::default())?;
    step("drawn");
    let file = std::io::BufWriter::new(std::fs::File::create(picture)?);
    let mut encoder = png::Encoder::new(file, size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(())
}
