//! `cargo run -p ecad-product --example plugs PROJECT...`: what the plugs of a board are taken for.

use ecad_product::{Member, family};

fn main() {
    for p in std::env::args().skip(1) {
        println!("{p}");
        let member = match Member::open(p.as_ref()) {
            Ok(m) => m,
            Err(why) => {
                println!("  {why}");
                continue;
            }
        };
        for plug in member.plugs() {
            let kind = family::family(plug).map_or("-", |f| f.name);
            let nets: Vec<String> = plug.contacts().take(12).map(|(_, p)| format!("{}:{}", p.number, member.net_of(p).map_or("-".into(), |n| n.title().unwrap_or("?".into())))).collect();
            println!("  {:<5} {:<20} {:?} {:<60} {}", plug.reference, kind, family::half(plug), plug.footprint, nets.join(" "));
        }
    }
}
