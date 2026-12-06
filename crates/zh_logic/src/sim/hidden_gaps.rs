//! The places a run may differ from the reference without any checkpoint showing it
//! yet: re-entrant module calls the port refused and AI seam methods answered by a
//! constant. Slices 1 and 2 of section 7 of the 2026-12-04 architecture review (in git history; its
//! findings' status is in `docs/ARCHITECTURE_REVIEW_2026-12-06.md`).
//!
//! The counts are diagnostics outside the game state (`SimWorld::refused_dispatches`,
//! `CountedNoAiSeams`). This turns them into a check: [`HiddenGaps::is_clean`] is
//! false when a run reached a refusal that [`reentry_is_accounted`] does not allow or
//! a seam method that [`is_tap`] does not list. `zh-sim --fail-on-gaps` and the
//! generated-game comparison (`golden_game_crc_long.rs`, `gen_games.py compare`) fail
//! on it. Tests: the unit tests below.

use std::collections::BTreeMap;

use super::{reentry_is_accounted, SimContext};
use crate::ai::seams::{is_tap, seam_call_counts};

/// One refused re-entrant dispatch: the reference hook (or `file:line` of an
/// unlabelled site), the module refused, the module executing, and how often.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub site: String,
    pub module: String,
    pub caller: String,
    pub count: u64,
}

/// What a run reached.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenGaps {
    /// Refusals nothing accounts for: the reference runs the call and the port did not.
    pub refused: Vec<Refusal>,
    /// Refusals that change nothing (see [`reentry_is_accounted`]).
    pub accounted: Vec<Refusal>,
    /// Seam methods whose constant answer replaces engine code.
    pub seam_gaps: Vec<(String, u64)>,
    /// Seam methods the port answers itself (see [`is_tap`]).
    pub seam_taps: Vec<(String, u64)>,
}

impl HiddenGaps {
    /// The gaps of the run of `sim`.
    pub fn of(sim: &SimContext) -> Self {
        Self::from_counts(
            &sim.world.refused_dispatches,
            seam_call_counts(&sim.ai_seams),
        )
    }

    /// The gaps of these counts (`SimWorld::refused_dispatches` and the seam calls).
    pub fn from_counts(
        refused: &BTreeMap<(String, String, String), u64>,
        seam_calls: Vec<(&'static str, u64)>,
    ) -> Self {
        let mut gaps = Self::default();
        for ((site, module, caller), &count) in refused {
            let refusal = Refusal {
                site: site.clone(),
                module: module.clone(),
                caller: caller.clone(),
                count,
            };
            if reentry_is_accounted(site, module) {
                gaps.accounted.push(refusal);
            } else {
                gaps.refused.push(refusal);
            }
        }
        for (method, count) in seam_calls {
            let list = if is_tap(method) {
                &mut gaps.seam_taps
            } else {
                &mut gaps.seam_gaps
            };
            list.push((method.to_owned(), count));
        }
        gaps
    }

    /// Nothing the checks fail on was reached.
    pub fn is_clean(&self) -> bool {
        self.refused.is_empty() && self.seam_gaps.is_empty()
    }

    /// How many distinct offenders there are.
    pub fn offender_count(&self) -> usize {
        self.refused.len() + self.seam_gaps.len()
    }

    /// One line per offender, with its site and count.
    pub fn offenders(&self) -> Vec<String> {
        let refused = self.refused.iter().map(|r| {
            format!(
                "refused dispatch {} {} (from {}): {}",
                r.site, r.module, r.caller, r.count
            )
        });
        let seams = self
            .seam_gaps
            .iter()
            .map(|(method, count)| format!("seam gap {method}: {count}"));
        refused.chain(seams).collect()
    }

    /// The offenders on one line for a report row (`gaps=N` and the first few), or
    /// `None` when the run is clean. Contains no `;` so that a row stays one field.
    pub fn row_text(&self) -> Option<String> {
        if self.is_clean() {
            return None;
        }
        let names: Vec<String> = self
            .refused
            .iter()
            .map(|r| format!("{}/{}x{}", r.site, r.module, r.count))
            .chain(self.seam_gaps.iter().map(|(m, c)| format!("seam:{m}x{c}")))
            .collect();
        Some(format!("{} {}", self.offender_count(), names.join(",")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(
        site: &str,
        module: &str,
        caller: &str,
        count: u64,
    ) -> BTreeMap<(String, String, String), u64> {
        BTreeMap::from([(
            (site.to_owned(), module.to_owned(), caller.to_owned()),
            count,
        )])
    }

    #[test]
    fn a_run_with_nothing_unaccounted_is_clean() {
        // `RadarUpgrade` asks only the `RadarUpdate`; the tap methods answer as the
        // reference does.
        let gaps = HiddenGaps::from_counts(
            &refused("extendRadar", "RadarUpgrade", "RadarUpgrade", 3),
            vec![("group_order", 11), ("replaces_state", 5)],
        );
        assert!(gaps.is_clean());
        assert_eq!(gaps.accounted.len(), 1);
        assert_eq!(gaps.seam_taps.len(), 2);
        assert!(gaps.offenders().is_empty());
        assert_eq!(gaps.row_text(), None);
        assert!(HiddenGaps::default().is_clean());
    }

    #[test]
    fn an_unaccounted_refusal_fails_the_check() {
        // The `RadarUpdate` is the one `extendRadar` acts on.
        let gaps = HiddenGaps::from_counts(&refused("extendRadar", "RadarUpdate", "X", 2), vec![]);
        assert!(!gaps.is_clean());
        assert_eq!(
            gaps.offenders(),
            ["refused dispatch extendRadar RadarUpdate (from X): 2"]
        );
        // So does a site that is not labelled with a hook.
        let gaps = HiddenGaps::from_counts(&refused("a.rs:1", "M", "C", 1), vec![]);
        assert!(!gaps.is_clean());
    }

    #[test]
    fn a_gap_seam_fails_the_check() {
        let gaps =
            HiddenGaps::from_counts(&BTreeMap::new(), vec![("group_order", 1), ("find_path", 4)]);
        assert!(!gaps.is_clean());
        assert_eq!(gaps.offenders(), ["seam gap find_path: 4"]);
        assert_eq!(gaps.row_text().as_deref(), Some("1 seam:find_pathx4"));
    }

    #[test]
    fn a_default_context_is_clean() {
        assert!(HiddenGaps::of(&SimContext::new()).is_clean());
    }

    /// A refusal at a site without a hook label is keyed by `file:line`, which moves
    /// whenever the file is edited, so `reentry_is_accounted` could not name it. Every
    /// call in the simulation goes through `dispatch_hook` with the reference's method
    /// name (the `file:line` key remains for tests, which are not scanned).
    #[test]
    fn every_dispatch_in_the_simulation_names_its_reference_hook() {
        fn scan(dir: &std::path::Path, needle: &str, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("source directory") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    scan(&path, needle, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).expect("source file");
                    for (n, line) in text.lines().enumerate() {
                        if !line.trim_start().starts_with("//") && line.contains(needle) {
                            found.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        scan(&src, &format!("{}(", "dispatch_module"), &mut found);
        assert!(
            found.is_empty(),
            "use dispatch_hook(Some(\"<C++ method>\"), ..) at: {found:?}"
        );
    }

    /// A site that checks `is_executing` and skips the dispatch itself hides the
    /// refusal from the counter (the 2026-12-06 review, finding 1). `dispatch_hook`
    /// refuses an executing module anyway and counts it, so call it directly. Reading
    /// the sidecar or deferring an operation while the module executes is the
    /// mechanism, not a skip, and stays allowed.
    #[test]
    fn no_dispatch_is_skipped_by_an_is_executing_check() {
        fn scan(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("source directory") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    scan(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).expect("source file");
                    let lines: Vec<&str> = text.lines().collect();
                    for (n, line) in lines.iter().enumerate() {
                        let code = line.trim_start();
                        if code.starts_with("//")
                            || !code.contains(concat!("is_exec", "uting("))
                            || code.contains("fn is_executing")
                        {
                            continue;
                        }
                        let next = lines[n + 1..lines.len().min(n + 5)].join("\n");
                        if next.contains("dispatch_hook(")
                            && !next.contains("push_deferred_op")
                            && !next.contains("ModuleSidecar")
                        {
                            found.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        scan(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
        assert!(
            found.is_empty(),
            "call dispatch_hook directly; it refuses and counts a re-entrant call: {found:?}"
        );
    }
}
