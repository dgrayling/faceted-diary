fn main() {
    println!("cargo:rustc-env=BUILD_INFO={}", build_info());
}

// ---- Build info: the commit this build came from, logged to the browser console on load ----

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

/// "build <short hash> — <subject>", or "unknown" for each part outside a git checkout.
/// Also tells cargo to rerun this script when HEAD moves (commit, checkout, reset).
fn build_info() -> String {
    if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        println!("cargo:rerun-if-changed={dir}/HEAD");
        println!("cargo:rerun-if-changed={dir}/logs/HEAD");
    }
    let hash = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let subject = git(&["log", "-1", "--pretty=%s"]).unwrap_or_else(|| "unknown".into());
    format!("build {hash} — {subject}")
}
