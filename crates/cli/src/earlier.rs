use ecad_earlier::Store;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// `ecad earlier FILE [--back N]`
pub fn run(file: &str, options: &[&str]) -> crate::Outcome {
    let path = Path::new(file);
    let store = Store::here().ok_or("there is no folder to keep versions in")?;
    let all = store.versions(path);
    match options {
        [] if all.is_empty() => println!("no earlier version of {file} was kept"),
        [] => {
            for (i, v) in all.iter().enumerate() {
                println!("{:3}  {}{}", i + 1, v.age(), match v.then() {
                    t if t.is_empty() => t,
                    t => format!(". {t}"),
                });
            }
        }
        ["--back", n] => {
            let n: usize = n.parse().map_err(|_| "expected the number of a version")?;
            let version = n.checked_sub(1).and_then(|i| all.get(i)).ok_or("there is no version with this number")?;
            let files = version.read()?;
            let paths: Vec<PathBuf> = files.iter().map(|f| f.0.clone()).collect();
            // The one of now must not get lost either, so without it nothing is written.
            store.keep(path, &paths, &["Go back to an earlier version".to_owned()])?;
            for (path, text) in files {
                std::fs::write(&path, text)?;
                println!("wrote {}, as it was {}", path.display(), version.age().to_lowercase());
            }
        }
        _ => return Err("expected --back and the number of a version".into()),
    }
    Ok(ExitCode::SUCCESS)
}
