//! `try NAME...` prints what can stand in for parts.
fn main() {
    let libraries = ecad_library::Libraries::for_project(std::path::Path::new("."));
    let shelf = ecad_instead::Shelf::new(&libraries);
    for name in std::env::args().skip(1) {
        println!("== {name}");
        let (name, package) = name.split_once('@').unwrap_or((&name, ""));
        let part = shelf.original(name);
        let part = part.map(|p| if package.is_empty() { p } else { p.in_package(package) });
        match part.and_then(|o| shelf.find(&o)) {
            Err(e) => println!("{e}"),
            Ok(all) => {
                println!("{} found", all.len());
                for s in all.iter().take(7) {
                    println!("  {} | {} | {:?}", s.id, s.description, s.notes);
                }
            }
        }
    }
}
