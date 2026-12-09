use crate::rules::FEATURE_PREFIX;
use serde_json::Value;

pub const MAX_CLAIMS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Claim {
    WholeProject,
    Path(String),
    Feature(String),
}

impl Claim {
    pub fn describe(&self) -> String {
        match self {
            Self::WholeProject => "the whole project".into(),
            Self::Path(path) => Value::String(path.clone()).to_string(),
            Self::Feature(feature) => format!(
                "{} (its files are not read before a quest starts, so it counts as the whole project)",
                Value::String(format!("{FEATURE_PREFIX}{feature}"))
            ),
        }
    }

    fn is_everywhere(&self) -> bool {
        matches!(self, Self::WholeProject | Self::Feature(_))
    }

    pub fn covers(&self, path: &str) -> bool {
        match self {
            Self::Path(claim) => is_within(path, claim),
            _ => true,
        }
    }
}

fn is_within(path: &str, folder: &str) -> bool {
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub fn parse_claims(touches: &[String]) -> Vec<Claim> {
    if touches.is_empty() {
        return vec![Claim::WholeProject];
    }
    touches
        .iter()
        .map(|touch| match touch.strip_prefix(FEATURE_PREFIX) {
            Some(feature) => Claim::Feature(feature.to_owned()),
            None => Claim::Path(touch.trim_end_matches('/').to_owned()),
        })
        .collect()
}

pub fn claims_overlap<'a>(left: &'a [Claim], right: &'a [Claim]) -> Option<(&'a Claim, &'a Claim)> {
    left.iter().find_map(|one| {
        right
            .iter()
            .find(|other| match (one, other) {
                (Claim::Path(one), Claim::Path(other)) => {
                    is_within(one, other) || is_within(other, one)
                }
                _ => one.is_everywhere() || other.is_everywhere(),
            })
            .map(|other| (one, other))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn every_path() -> Vec<String> {
        let mut paths = vec![String::new()];
        let mut all = Vec::new();
        for _ in 0..3 {
            paths = paths
                .iter()
                .flat_map(|prefix| {
                    ["a", "b", "ab"].map(|segment| {
                        if prefix.is_empty() {
                            segment.to_owned()
                        } else {
                            format!("{prefix}/{segment}")
                        }
                    })
                })
                .collect();
            all.extend(paths.clone());
        }
        all
    }

    fn files_under(claim: &Claim, universe: &[String]) -> BTreeSet<String> {
        universe
            .iter()
            .filter(|file| match claim {
                Claim::Path(path) => **file == *path || file.starts_with(&format!("{path}/")),
                _ => true,
            })
            .cloned()
            .collect()
    }

    fn every_claim() -> Vec<Claim> {
        let mut claims: Vec<Claim> = every_path().into_iter().map(Claim::Path).collect();
        claims.extend([
            Claim::WholeProject,
            Claim::Feature("x".into()),
            Claim::Feature("y".into()),
        ]);
        claims
    }

    #[test]
    fn two_single_claims_overlap_exactly_when_the_files_they_could_cover_meet() {
        let universe = every_path();
        let claims = every_claim();
        for left in &claims {
            for right in &claims {
                let expected = !files_under(left, &universe)
                    .is_disjoint(&files_under(right, &universe));

                let found = claims_overlap(std::slice::from_ref(left), std::slice::from_ref(right));

                assert_eq!(found.is_some(), expected, "{left:?} {right:?}");
                assert_eq!(
                    found.is_some(),
                    claims_overlap(std::slice::from_ref(right), std::slice::from_ref(left))
                        .is_some()
                );
            }
        }
    }

    #[test]
    fn sets_of_claims_overlap_when_any_pair_does_and_name_that_pair() {
        let claims = every_claim();
        for first in claims.iter().step_by(5) {
            for second in claims.iter().skip(1).step_by(7) {
                for right in claims.iter().step_by(3) {
                    let left = [first.clone(), second.clone()];
                    let expected = left.iter().find(|one| {
                        claims_overlap(std::slice::from_ref(*one), std::slice::from_ref(right))
                            .is_some()
                    });

                    let found = claims_overlap(&left, std::slice::from_ref(right));

                    assert_eq!(found.map(|(one, _)| one), expected);
                    assert!(found.is_none_or(|(_, other)| other == right));
                }
            }
        }
    }

    #[test]
    fn no_touches_claims_the_whole_project_and_a_claim_covers_what_lies_inside_it() {
        assert_eq!(parse_claims(&[]), [Claim::WholeProject]);
        let claims = parse_claims(&["src/auth/".into(), "feature:login".into()]);

        assert_eq!(
            claims,
            [
                Claim::Path("src/auth".into()),
                Claim::Feature("login".into())
            ]
        );
        assert!(claims[0].covers("src/auth"));
        assert!(claims[0].covers("src/auth/session.rs"));
        assert!(!claims[0].covers("src/authority.rs"));
        assert!(!claims[0].covers("src"));
        assert!(claims[1].covers("anything.txt"));
        assert!(Claim::WholeProject.covers("anything.txt"));
    }
}
