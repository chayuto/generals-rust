//! Generates the engine-backed `SimView`/`SimApi` implementation into `OUT_DIR`.
//!
//! Both traits are unions of per-topic sub-traits declared across `zh_logic/src/sim/`, and
//! each sub-trait requires every method, so the adapter has to name all of them. A
//! committed copy went stale on every new trait method and conflicted whenever two
//! branches regenerated it; building it here costs neither. `lib.rs` `include!`s the
//! result. Needs `python3` (or `python`), as the rest of the repository's tooling does.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let root = manifest.join("../..");
    let script = root.join("scripts/gen_engine_sim.py");
    let out =
        PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("engine_sim_generated.rs");
    println!("cargo:rerun-if-changed={}", script.display());
    // The unions are in `sim/mod.rs` and the sub-traits in the topic files beside it; a
    // directory is watched whole.
    println!(
        "cargo:rerun-if-changed={}",
        root.join("crates/zh_logic/src/sim").display()
    );
    println!("cargo:rerun-if-changed=build.rs");

    let mut last = String::from("no interpreter tried");
    for python in ["python3", "python"] {
        match Command::new(python)
            .arg(&script)
            .arg("--out")
            .arg(&out)
            .output()
        {
            Ok(done) if done.status.success() => return,
            Ok(done) => {
                last = format!("{python}: {}", String::from_utf8_lossy(&done.stderr));
                break;
            }
            Err(err) => last = format!("{python}: {err}"),
        }
    }
    panic!("scripts/gen_engine_sim.py failed ({last})");
}
