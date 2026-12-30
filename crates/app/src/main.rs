// Else a black window for text opens too. For terminals there is `ecad`.
#![cfg_attr(windows, windows_subsystem = "windows")]

use ecad_app::install::Reach;
use ecad_app::{install, start, window};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const HELP: &str = "\
Falkonda: opens a KiCad project, board or schematic in a window

  ecad-app [--look] [FILE.kicad_pro | FILE.kicad_pcb | FILE.kicad_sch]
  ecad-app --install | --remove
  ecad-app serve

With --look nothing can be changed.

A design of another program, such as FILE.PcbDoc or FILE.brd, becomes a KiCad project in a new folder first.

serve connects an AI program to the design that is open in the window. Such programs start it by themselves,
see 'Work with an AI' in the window.

--install puts the program into the app menu (Linux) and makes the command `ecad`, --remove takes both away
again. A double click on the program installs it too, while its name begins with \"Install\". Under the name
`ecad` it is that command, without a window: see `ecad help`.
";

fn main() -> ExitCode {
    if std::env::args_os().next().is_some_and(|name| install::is_command(Path::new(&name))) {
        return ecad_cli::run();
    }
    let mut args = std::env::args_os().skip(1).peekable();
    // An AI program that is to work in the window starts it like this.
    if args.peek().is_some_and(|a| a == "serve") {
        return ecad_cli::run();
    }
    let result = if args.peek().is_some_and(|a| a == "--install") {
        put_in_menu(false)
    } else if args.peek().is_some_and(|a| a == "--remove") {
        take_from_menu()
    } else if args.peek().is_none()
        && std::env::current_exe().is_ok_and(|program| install::is_installer(&program))
    {
        put_in_menu(true)
    } else {
        let looks_only = args.next_if(|a| a == "--look").is_some();
        let file = args.next().map(PathBuf::from);
        let wants_help =
            file.as_ref().is_some_and(|f| f.as_os_str().to_string_lossy().starts_with('-'));
        if wants_help || args.next().is_some() {
            print!("{HELP}");
            return ExitCode::from(2);
        }
        start::run(file, looks_only)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            start::report(&e.to_string());
            ExitCode::FAILURE
        }
    }
}

fn put_in_menu(open: bool) -> Result<(), window::Error> {
    if !cfg!(target_os = "linux") {
        return Err("only Linux has this menu. For Windows there is Falkonda-Setup.exe".into());
    }
    let data = install::data_folder().ok_or("there is no home folder")?;
    let program = install::install(&std::env::current_exe()?, &data)
        .map_err(|e| format!("Falkonda could not be installed in {}: {e}", data.display()))?;
    println!("Falkonda is in the app menu now.");
    if let Some(folder) = install::command_folder() {
        println!("{}", about_command(&program, &folder));
    }
    if open {
        Command::new(program).spawn()?;
    }
    Ok(())
}

/// Makes the command, and says how to use it. The window is installed even if this fails.
fn about_command(program: &Path, folder: &Path) -> String {
    let path = std::env::var_os("PATH").unwrap_or_default();
    match install::link(program, folder, &path) {
        Ok(Reach::Ready) => {
            "The command `ecad` works in every terminal: try `ecad help`.".to_owned()
        }
        Ok(Reach::NotInPath) => format!(
            "The command is {}/ecad. That folder is not in your PATH yet: many systems add it when \
             you log in again.",
            folder.display()
        ),
        Ok(Reach::Taken(other)) => format!(
            "Something else is called ecad already: {}. It stays as it is. Our command is this \
             program under the name `ecad`: {}",
            other.display(),
            program.display()
        ),
        Err(e) => format!("The command `ecad` could not be made in {}: {e}", folder.display()),
    }
}

fn take_from_menu() -> Result<(), window::Error> {
    let data = install::data_folder().ok_or("there is no home folder")?;
    if let Some(folder) = install::command_folder() {
        install::unlink(&data, &folder)
            .map_err(|e| format!("the command `ecad` could not be removed: {e}"))?;
    }
    install::remove(&data).map_err(|e| format!("Falkonda could not be removed: {e}"))?;
    println!("Falkonda is gone from the app menu. Your designs and settings stay.");
    Ok(())
}
