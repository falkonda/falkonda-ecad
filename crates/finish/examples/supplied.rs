//! What is known about the supplies of boards, and which of them people gave an area on an outer layer.

use ecad_board::{Board, Layer, NetId};
use ecad_intent::Intent;
use ecad_roles::{NetKind, Roles};
use ecad_rules::Rules;
use ecad_shape::Places;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for file in std::env::args().skip(1) {
        let board = Board::open(Path::new(&file))?;
        let roles = Roles::of(&board);
        let intent = Intent::of(&board, &roles, &Rules::load(&board, &Places::new(&board)));
        println!("{file}");
        for net in (1..board.nets.len() as u32).map(NetId) {
            let what = intent.net(net);
            let is_outer = |l: ecad_board::LayerSet| l.contains(Layer::F_CU) || l.contains(Layer::B_CU);
            let has_area = board.zones.iter().any(|z| z.keepout.is_none() && z.teardrop.is_none() && z.net == net && is_outer(z.layers));
            if what.kind == NetKind::Ground || what.kind != NetKind::Supply && !has_area {
                continue;
            }
            let pads = board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.net == net).count();
            let feeds = what.feeds.iter().map(|f| f.amps).fold(0.0, f64::max);
            println!("  {} {:?} area {} pads {pads} amps {:?} feeds {feeds} volts {:?}", board.nets[net.0 as usize], what.kind, has_area as u8, what.amps.as_ref().map(|a| a.amps), what.volts);
        }
    }
    Ok(())
}
