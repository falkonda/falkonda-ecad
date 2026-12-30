//! A little arithmetic with places.

use ecad_space::Place;

pub type V = [f32; 3];

pub fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn mul(a: V, k: f32) -> V {
    a.map(|v| v * k)
}

pub fn dot(a: V, b: V) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

pub fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

pub fn normal(a: V) -> V {
    mul(a, 1.0 / length(a).max(1e-12))
}

pub fn middle(all: impl Iterator<Item = V>) -> V {
    let (sum, count) = all.fold(([0.0; 3], 0), |(s, n), p| (add(s, p), n + 1));
    mul(sum, 1.0 / (count.max(1) as f32))
}

/// A box, by its smallest and its largest corner.
pub type Room = [V; 2];

pub const NOWHERE: Room = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];

pub fn with(room: Room, p: V) -> Room {
    [std::array::from_fn(|i| room[0][i].min(p[i])), std::array::from_fn(|i| room[1][i].max(p[i]))]
}

pub fn both(a: Room, b: Room) -> Room {
    with(with(a, b[0]), b[1])
}

/// What two boxes share, with less than nothing in it if they are apart.
pub fn shared(a: Room, b: Room) -> Room {
    [std::array::from_fn(|i| a[0][i].max(b[0][i])), std::array::from_fn(|i| a[1][i].min(b[1][i]))]
}

/// How deep two boxes are in each other, along the shortest way out. Below zero if they are apart.
pub fn depth(a: Room, b: Room) -> f32 {
    let [min, max] = shared(a, b);
    (0..3).map(|i| max[i] - min[i]).fold(f32::INFINITY, f32::min)
}

/// The box around a box that was put somewhere.
pub fn moved(place: &Place, room: Room) -> Room {
    if room[0][0] > room[1][0] {
        return NOWHERE;
    }
    (0..8).fold(NOWHERE, |out, i| with(out, place.point(std::array::from_fn(|k| room[i >> k & 1][k]))))
}
