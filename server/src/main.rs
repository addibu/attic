
use std::{env, net::SocketAddr, path::PathBuf, process::exit, time::Duration};

const HELP: &str = "Attic, your files on your own machine.

  attic                        Starts the server
  attic password <name>        Gives this account a new password, and turns off its two-factor authentication
  attic check                  Checks that every file is present and intact
  attic sync <folder> [<address> <name> [<folder in Attic>]]
                                 Keeps a folder on this computer identical to one in an Attic.
                                 Asks for an app password, to be created in Settings > My account.
                                 --once: a single pass; --delete: accepts a large number of deletions
  attic version

For extension developers:
  attic new-extension <folder>          Creates an extension that works, ready to be changed
  attic check-extension <folder>...     Says what is left to fix before publishing it

Settings (environment variables):
  ATTIC_DATA_DIR     Data folder (data)
  ATTIC_ADDRESS      Address to listen on (127.0.0.1:8420)
  ATTIC_EXTENSIONS   Extensions folder (<data>/extensions)
  ATTIC_GITHUB       Mirror to download extensions from (https://codeload.github.com)";

type Failure = Box<dyn std::error::Error>;

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("Error: {}", e.to_string());
        exit(1);
    }
}

async fn run() -> Result<(), Failure> {
    let data = env::var("ATTIC_DATA_DIR").map_or_else(|_| "data".into(), PathBuf::from);
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve(data).await,
        ["password", name] => {
            println!("New password for {name}: {}", attic::auth::reset(&attic::existing(&data)?, name)?);
            Ok(())
        }
        ["check"] => {
            let report = attic::files::verify(&attic::existing(&data)?, &data)?;
            report.problems.iter().for_each(|p| println!("{p}"));
            println!("{} files checked, {} problem(s).", report.checked, report.problems.len());
            exit(if report.problems.is_empty() { 0 } else { 1 })
        }
        ["new-extension", dir] => {
            attic::catalog::create(dir.as_ref())?;
            println!("Extension created in {dir}. What to do next: docs/extensions.md");
            Ok(())
        }
        ["check-extension", ref dirs @ ..] if !dirs.is_empty() => {
            let mut ready = true;
            for dir in dirs {
                let found = attic::catalog::review(dir.as_ref());
                println!("{dir}: {}", if found.is_empty() { "ready" } else { "needs fixing" });
                found.iter().for_each(|f| println!("  - {f}"));
                ready &= found.is_empty();
            }
            exit(if ready { 0 } else { 1 })
        }
        ["sync", ref rest @ ..] if !rest.is_empty() => {
            let (options, words): (Vec<&str>, Vec<&str>) = rest.iter().partition(|a| a.starts_with("--"));
            if options.iter().any(|o| !["--once", "--delete"].contains(o)) || words.is_empty() || words.len() == 2 || words.len() > 4 {
                println!("{HELP}");
                exit(2)
            }
            let account = match words[1..] {
                [address, name, ref folder @ ..] => Some(attic::sync::Account {
                    address: address.trim_end_matches('/').into(),
                    name: name.into(),
                    password: secret()?,
                    folder: folder.first().unwrap_or(&"").to_string(),
                }),
                _ => None,
            };
            let dir = PathBuf::from(words[0]);
            let (sure, once) = (options.contains(&"--delete"), options.contains(&"--once"));
            Ok(tokio::task::spawn_blocking(move || attic::sync::run(&dir, account, sure, once)).await??)
        }
        ["version"] => {
            println!("Attic {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            println!("{HELP}");
            exit(2)
        }
    }
}

/// The app password: never in the command, which other programs can read.
fn secret() -> Result<String, Failure> {
    if let Ok(p) = env::var("ATTIC_PASSWORD") {
        return Ok(p);
    }
    println!("App password:");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().into())
}

async fn serve(data: PathBuf) -> Result<(), Failure> {
    let extensions = env::var("ATTIC_EXTENSIONS").map_or_else(|_| data.join("extensions"), PathBuf::from);
    // By default, only this computer can connect.
    let addr: SocketAddr = env::var("ATTIC_ADDRESS").unwrap_or_else(|_| "127.0.0.1:8420".into()).parse()?;
    let state = attic::State::open(&data, &extensions)?;
    if let Ok(mirror) = env::var("ATTIC_GITHUB") {
        let _ = state.github.set(mirror);
    }
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| format!("cannot listen on {addr}: {e}"))?;

    let cleaner = state.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = attic::items::purge(&cleaner) {
                eprintln!("Could not clean up the trash: {}", e.1);
            }
            if let Err(e) = attic::full::tidy(&cleaner) {
                eprintln!("Could not clean up the temporary copies: {}", e.1);
            }
            if let Err(e) = attic::uploads::expire(&cleaner) {
                eprintln!("Could not clean up the abandoned uploads: {}", e.1);
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });

    let worker = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let photos = worker.clone();
            if let Ok(Err(e)) = tokio::task::spawn_blocking(move || attic::photos::tick(&photos)).await {
                eprintln!("Photo dates: {}", e.1);
            }
            if let Err(e) = attic::background::tick(&worker).await {
                eprintln!("Background tasks: {}", e.1);
            }
        }
    });

    // The extensions' programs run on this machine: they use the local address.
    let _ = state.home.set(if addr.ip().is_unspecified() { format!("http://127.0.0.1:{}", addr.port()) } else { format!("http://{addr}") });
    if let Err(e) = attic::full::sync(&state) {
        eprintln!("Full-access extensions: {}", e.1);
    }

    println!("Attic is listening on http://{addr}");
    println!("Data: {}", data.canonicalize()?.display());
    println!("Extensions: {}", extensions.canonicalize()?.display());
    let service = attic::app(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::select! {
        r = async { axum::serve(listener, service).await } => r?,
        () = stop() => println!("Stopping."),
    }
    attic::editor::save_all(&state).await;
    state.close();
    Ok(())
}

async fn stop() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("system signals");
        tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = ctrl_c.await;
}
