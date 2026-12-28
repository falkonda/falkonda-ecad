use crate::Outcome;
use ecad_renew::{Error, FALKONDA, Version, installed, newest, plain, renew};
use std::process::ExitCode;

const PAGE: &str = "https://github.com/falkonda/falkonda-ecad/releases/latest";

/// `ecad upgrade [--look | --back]`
pub fn run(options: &[&str]) -> Outcome {
    upgrade(options).map_err(|e| e.to_string())?;
    Ok(ExitCode::SUCCESS)
}

fn upgrade(options: &[&str]) -> Result<(), Error> {
    let own = env!("CARGO_PKG_VERSION");
    match (options, installed()) {
        (["--look"], _) => look(own)?,
        ([], Some(place)) => match renew(&FALKONDA, &place, |words| println!("{words}"))? {
            None => println!("Falkonda {own} is the newest version"),
            // On Windows the installer goes on when this command has ended.
            Some(v) if cfg!(windows) => println!("version {v} is being put in place of {own}"),
            Some(v) => println!("this is Falkonda {v} now. `ecad upgrade --back` goes back to {own}"),
        },
        (["--back"], Some(place)) => println!("this is Falkonda {} again", place.go_back(true)?),
        ([] | ["--back"], None) => {
            return Err(format!("this copy was not installed, so it can't renew itself. See {PAGE}").into());
        }
        _ => return Err("usage: ecad upgrade [--look | --back]".into()),
    }
    Ok(())
}

/// Tells what there is, and changes nothing.
fn look(own: &str) -> Result<(), Error> {
    let release = newest(&FALKONDA)?;
    if Version::parse(own).is_some_and(|own| release.version <= own) {
        println!("Falkonda {own} is the newest version");
        return Ok(());
    }
    println!("Falkonda {} is out, this is {own}. What is new:", release.version);
    for line in plain(&release.notes) {
        println!("  {line}");
    }
    Ok(())
}
