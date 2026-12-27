use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use convertmp4::args::{self, Action, Input, Options};
use convertmp4::display::Display;
use convertmp4::install;
use convertmp4::tools::Tools;
use convertmp4::translate::translate;
use convertmp4::{Failure, Stage, convert, convert_link, create_dir, default_output_dir};

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();

    let action = match args::parse(&argv) {
        Ok(action) => action,
        Err(e) => {
            eprintln!("Erreur : {e}\nAide : convertmp4 --help");
            return ExitCode::from(2);
        }
    };

    match action {
        Action::Help => {
            print!("{}", args::HELP);
            ExitCode::SUCCESS
        }
        Action::Version => {
            println!("convertmp4 {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Action::Install { translation } => match install::install(
            [true, translation, translation],
            true,
            &AtomicBool::new(false),
            &|what, percent| print!("\r{percent} % : {what}          "),
        ) {
            Ok(()) => {
                println!("\rTout est prêt.              ");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("Erreur : {e}");
                ExitCode::FAILURE
            }
        },
        Action::Run(opts) if opts.inputs.is_empty() => interactive(opts),
        Action::Run(opts) => match run(&opts) {
            Ok(0) => ExitCode::SUCCESS,
            Ok(_) => ExitCode::FAILURE,
            Err(e) => {
                eprintln!("Erreur : {e}");
                ExitCode::FAILURE
            }
        },
    }
}

/// Lancement sans argument (double-clic) : on colle des liens, une ligne vide pour quitter.
fn interactive(mut opts: Options) -> ExitCode {
    println!("Collez un lien ou glissez un fichier, puis Entrée (ligne vide pour quitter).");
    let mut failures = 0;
    loop {
        print!("> ");
        let _ = io::stdout().flush();
        let mut line = String::new();
        match io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            break;
        }
        match args::parse_line(&line) {
            Ok(inputs) => {
                opts.inputs = inputs;
                match run(&opts) {
                    Ok(n) => failures += n,
                    Err(e) => {
                        failures += 1;
                        eprintln!("Erreur : {e}");
                    }
                }
            }
            Err(e) => eprintln!("Erreur : {e}"),
        }
    }
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Traite toutes les entrées en parallèle et renvoie le nombre d'échecs.
fn run(opts: &Options) -> Result<usize, String> {
    let needs_download = opts.inputs.iter().any(|i| matches!(i, Input::Url(_)));
    let tools = Tools::find(needs_download, false)?;

    let start = Instant::now();
    let total = opts.inputs.len();
    let display = Display::new(total, io::stdout().is_terminal());
    let next = AtomicUsize::new(0);
    let failures = AtomicUsize::new(0);
    // Deux entrées ne doivent jamais écrire dans le même fichier de sortie.
    let reserved: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    std::thread::scope(|scope| {
        for _ in 0..opts.jobs.min(total) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(input) = opts.inputs.get(index) else {
                        break;
                    };
                    match process(index, input, opts, &tools, &display, &reserved) {
                        Ok(files) => {
                            for file in files {
                                display.line(&format!("OK     {}", describe(&file)));
                            }
                        }
                        Err(e) => {
                            failures.fetch_add(1, Ordering::Relaxed);
                            display.line(&format!("ÉCHEC  {input}\n       {e}"));
                        }
                    }
                    display.finish(index);
                }
            });
        }
    });

    let failed = failures.into_inner();
    println!(
        "{}/{} réussi(s) en {:.1} s",
        total - failed,
        total,
        start.elapsed().as_secs_f32()
    );
    Ok(failed)
}

fn process(
    index: usize,
    input: &Input,
    opts: &Options,
    tools: &Tools,
    display: &Display,
    reserved: &Mutex<Vec<PathBuf>>,
) -> Result<Vec<PathBuf>, Failure> {
    let status = |stage: Stage| display.update(index, stage.to_string());
    match input {
        Input::Url(url) => {
            let dir = match &opts.output {
                Some(dir) => dir.clone(),
                None => default_output_dir(),
            };
            let result = convert_link(url, &dir, index, opts, tools, &status)?;
            if let Some(warning) = result.warning {
                display.line(&format!("NOTE   {url}\n       {warning}"));
            }
            let mut files = result.files;
            if let Some(lang) = opts.translate {
                for i in 0..files.len() {
                    files.push(translate(&files[i], &dir, lang, tools, &status)?);
                }
            }
            Ok(files)
        }
        Input::File(path) => {
            let dir = match &opts.output {
                Some(dir) => dir.clone(),
                None => path.parent().unwrap_or(Path::new("")).to_path_buf(),
            };
            if !dir.as_os_str().is_empty() {
                create_dir(&dir)?;
            }
            if let Some(lang) = opts.translate {
                return Ok(vec![translate(path, &dir, lang, tools, &status)?]);
            }
            let target = {
                let mut reserved = reserved.lock().unwrap();
                let target = convert::free_target(path, &dir, &reserved);
                reserved.push(target.clone());
                target
            };
            convert::to_mp4(path, &target, tools, &status)?;
            Ok(vec![target])
        }
    }
}

fn describe(file: &Path) -> String {
    match std::fs::metadata(file) {
        Ok(m) => format!("{} ({:.1} Mo)", file.display(), m.len() as f64 / 1e6),
        Err(_) => file.display().to_string(),
    }
}
