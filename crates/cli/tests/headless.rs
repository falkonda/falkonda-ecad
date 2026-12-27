//! The command goes to computers without a screen: nothing for windows, graphics cards or sound may come in.

use std::process::Command;

#[test]
fn nothing_for_a_screen_or_sound_is_in_it() {
    let mut tree = Command::new(env!("CARGO"));
    tree.args(["tree", "-p", "ecad-cli", "-e", "normal", "--prefix", "none", "--offline"]);
    let out = tree.current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let all = String::from_utf8(out.stdout).unwrap();
    let names: Vec<&str> = all.lines().filter_map(|l| l.split(' ').next()).collect();
    assert!(names.contains(&"ecad-board"));
    for unwanted in ["ecad-app", "wgpu", "winit", "cpal", "rfd", "arboard", "cosmic-text", "wayland-sys", "x11-dl"] {
        assert!(!names.contains(&unwanted), "{unwanted} is in the command");
    }
}
