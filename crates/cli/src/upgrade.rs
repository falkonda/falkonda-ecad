use crate::Outcome;
use ecad_renew::{Error, FALKONDA, Place, Source, Version, installed, newest, plain, renew};
use std::process::ExitCode;

const PAGE: &str = "https://github.com/falkonda/falkonda-ecad/releases/latest";

/// `ecad upgrade [--look | --back]`
pub fn run(options: &[&str]) -> Outcome {
    let own = env!("CARGO_PKG_VERSION");
    upgrade(options, own, &FALKONDA, installed(), PAGE).map_err(|e| e.to_string())?;
    Ok(ExitCode::SUCCESS)
}

/// The same for a program that has this command in it: its version, where new ones come from, where it is
/// installed, and the page to get it from by hand.
pub fn upgrade(options: &[&str], own: &str, source: &Source, place: Option<Place>, page: &str) -> Result<(), Error> {
    match (options, place) {
        (["--look"], _) => look(own, source)?,
        ([], Some(place)) => match renew(source, &place, |words| println!("{words}"))? {
            None => println!("Falkonda {own} is the newest version"),
            // On Windows the installer goes on when this command has ended.
            Some(v) if cfg!(windows) => println!("version {v} is being put in place of {own}"),
            Some(v) => println!("this is Falkonda {v} now. `ecad upgrade --back` goes back to {own}"),
        },
        (["--back"], Some(place)) => println!("this is Falkonda {} again", place.go_back(true)?),
        ([] | ["--back"], None) => {
            return Err(format!("this copy was not installed, so it can't renew itself. See {page}").into());
        }
        _ => return Err("usage: ecad upgrade [--look | --back]".into()),
    }
    Ok(())
}

/// Tells what there is, and changes nothing.
fn look(own: &str, source: &Source) -> Result<(), Error> {
    let now = Version::parse(own).ok_or("this copy has no version")?;
    let release = newest(source, now)?;
    if release.version <= now {
        println!("Falkonda {own} is the newest version");
        return Ok(());
    }
    println!("Falkonda {} is out, this is {own}. What is new:", release.version);
    for line in plain(&release.notes) {
        println!("  {line}");
    }
    Ok(())
}
