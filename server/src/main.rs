use std::{fs, path::PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use server::db::Db;

#[derive(Parser)]
#[command(name = "diary", about = "Faceted diary server")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the web server
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 7778)]
        port: u16,
        #[arg(long, default_value = "diary.db")]
        db: String,
    },
    /// Set the login password (prompts twice) and sign out all sessions
    SetPassword {
        #[arg(long, default_value = "diary.db")]
        db: String,
        /// Read the password from stdin instead of prompting (no confirmation)
        #[arg(long)]
        stdin: bool,
    },
    /// Write a dated snapshot of the database and prune old snapshots
    Backup {
        #[arg(long, default_value = "diary.db")]
        db: String,
        #[arg(long)]
        dir: PathBuf,
        #[arg(long, default_value_t = 30)]
        keep: usize,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    match Cli::parse().cmd {
        Cmd::Serve { host, port, db } => {
            let db = Db::open(&db).with_context(|| format!("opening {db}"))?;
            let addr = format!("{host}:{port}");
            let listener = tokio::net::TcpListener::bind(&addr).await?;
            tracing::info!("diary listening on http://{addr}");
            axum::serve(listener, server::app(db))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
        }
        Cmd::SetPassword { db, stdin } => {
            let pw = if stdin {
                let mut s = String::new();
                std::io::stdin().read_line(&mut s)?;
                s.trim_end_matches(['\r', '\n']).to_string()
            } else {
                rpassword::prompt_password("New diary password: ")?
            };
            if pw.chars().count() < 10 {
                anyhow::bail!("use at least 10 characters");
            }
            if !stdin && rpassword::prompt_password("Repeat password: ")? != pw {
                anyhow::bail!("passwords did not match");
            }
            server::auth::set_password(&Db::open(&db)?, &pw)?;
            println!("Password set. All existing sessions were signed out.");
        }
        Cmd::Backup { db, dir, keep } => {
            fs::create_dir_all(&dir)?;
            let name = format!("diary-{}.db", chrono::Utc::now().format("%Y-%m-%d"));
            let dest = dir.join(&name);
            if dest.exists() {
                fs::remove_file(&dest)?;
            }
            Db::open(&db)?.backup_to(dest.to_str().context("non-utf8 path")?)?;
            tracing::info!("wrote {}", dest.display());

            let mut snaps: Vec<_> = fs::read_dir(&dir)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("diary-") && n.ends_with(".db"))
                })
                .collect();
            snaps.sort();
            let excess = snaps.len().saturating_sub(keep);
            for old in &snaps[..excess] {
                fs::remove_file(old)?;
                tracing::info!("pruned {}", old.display());
            }
        }
    }
    Ok(())
}
