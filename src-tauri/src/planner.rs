//! Goal planner: pick findings that reach "free N bytes" using the lowest-risk space first.
//! Pure functions, no I/O.

use crate::model::{Finding, Risk};

/// Order of preference: regenerable caches, then system/tool data (admin), then the user's own files.
fn tier(r: Risk) -> u8 {
    match r {
        Risk::Safe => 0,
        Risk::Admin => 1,
        Risk::Review => 2,
        Risk::Info => 9,
    }
}

/// Returns the ids to pre-select.
/// - `need = None`: only Safe findings (a sensible default with no goal).
/// - `need = Some(n)`: walk tiers in order, biggest first within a tier, until the selection covers `n`.
///   Estimated savings count at 80 % so the plan doesn't overpromise.
pub fn plan(findings: &[Finding], need: Option<u64>) -> Vec<String> {
    let mut cands: Vec<&Finding> = findings.iter().filter(|f| f.actionable() && f.auto).collect();
    cands.sort_by(|a, b| tier(a.risk).cmp(&tier(b.risk)).then(b.bytes.cmp(&a.bytes)));
    match need {
        None => cands.iter().filter(|f| f.risk == Risk::Safe).map(|f| f.id.clone()).collect(),
        Some(n) => {
            let mut got = 0u64;
            let mut out = Vec::new();
            for f in cands {
                if got >= n {
                    break;
                }
                got += if f.estimated { f.bytes / 10 * 8 } else { f.bytes };
                out.push(f.id.clone());
            }
            out
        }
    }
}

/// Space a selection is expected to free (estimates at 80 %).
pub fn expected(findings: &[Finding], selected: &[String]) -> u64 {
    findings
        .iter()
        .filter(|f| selected.contains(&f.id))
        .map(|f| if f.estimated { f.bytes / 10 * 8 } else { f.bytes })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Category, GB};

    fn f(id: &str, risk: Risk, gb: u64, estimated: bool) -> Finding {
        Finding {
            id: id.into(),
            category: Category::Caches,
            title: id.into(),
            detail: String::new(),
            risk,
            bytes: gb * GB,
            estimated,
            items: vec![],
            action: if risk == Risk::Info { Action::None } else { Action::DeleteContents { min_age_hours: 0 } },
            auto: true,
        }
    }

    #[test]
    fn never_auto_selects_system_behaviour_changes() {
        let mut fs = sample();
        let mut hib = f("hibernation", Risk::Admin, 12, false);
        hib.auto = false;
        fs.push(hib);
        assert!(!plan(&fs, Some(1000 * GB)).contains(&"hibernation".to_string()));
    }

    fn sample() -> Vec<Finding> {
        vec![
            f("downloads", Risk::Review, 10, false),
            f("temp", Risk::Safe, 2, false),
            f("browser", Risk::Safe, 6, false),
            f("winupdate", Risk::Admin, 3, false),
            f("compress", Risk::Review, 10, true),
            f("wsl", Risk::Info, 20, false),
        ]
    }

    #[test]
    fn no_goal_selects_only_safe() {
        assert_eq!(plan(&sample(), None), ["browser", "temp"]);
    }

    #[test]
    fn small_goal_stays_in_the_safe_tier() {
        assert_eq!(plan(&sample(), Some(5 * GB)), ["browser"]);
    }

    #[test]
    fn bigger_goals_escalate_tier_by_tier() {
        assert_eq!(plan(&sample(), Some(10 * GB)), ["browser", "temp", "winupdate"]);
        assert_eq!(plan(&sample(), Some(15 * GB)), ["browser", "temp", "winupdate", "downloads"]);
    }

    #[test]
    fn info_findings_are_never_selected() {
        let all = plan(&sample(), Some(1000 * GB));
        assert!(!all.contains(&"wsl".to_string()));
        assert_eq!(all.len(), 5);
    }

    #[test]
    fn estimates_count_at_80_percent() {
        let fs = vec![f("compress", Risk::Review, 10, true)];
        assert_eq!(expected(&fs, &["compress".into()]), 8 * GB);
    }
}
