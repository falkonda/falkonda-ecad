//! Which net new copper is most likely for.

use ecad_board::{Board, NetId};

/// Whether a net is ground, by its name.
pub fn is_ground(net: &str) -> bool {
    let name = net.rsplit('/').next().unwrap_or(net).to_uppercase();
    name.contains("GND") || ["VSS", "GROUND", "0V"].contains(&name.as_str())
}

/// The net that an area is most likely for: ground, or else the one with the most pads.
pub fn likely_net(board: &Board) -> String {
    let mut count = vec![0; board.nets.len()];
    for pad in board.footprints.iter().flat_map(|f| &f.pads) {
        if let Some(n) = count.get_mut(pad.net.0 as usize).filter(|_| pad.net != NetId::NONE) {
            *n += 1;
        }
    }
    let most = (0..count.len())
        .filter(|&i| count[i] > 0)
        .max_by_key(|&i| (is_ground(&board.nets[i]), count[i], !i));
    most.map_or(String::new(), |i| board.nets[i].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_has_many_names() {
        for (net, yes) in [("GND", true), ("/power/AGND", true), ("VSS", true), ("VSSA_EN", false)]
        {
            assert_eq!(is_ground(net), yes, "{net}");
        }
        assert!(!is_ground("/ground/OUT") && !is_ground(""));
    }
}
