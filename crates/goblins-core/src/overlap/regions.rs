use crate::shows::is_hidden;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MARGIN_LINES: u32 = 3;
pub const MAX_HUNKS_PER_FILE: usize = 64;
pub const MAX_PATH_BYTES: usize = 512;
const MAX_PATH_SEGMENTS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "(u32, u32)", into = "(u32, u32)")]
pub struct Region {
    from: u32,
    to: u32,
}

impl TryFrom<(u32, u32)> for Region {
    type Error = String;
    fn try_from((from, to): (u32, u32)) -> Result<Self, Self::Error> {
        Region::new(from, to).ok_or_else(|| format!("region {from}..{to} ends before it starts"))
    }
}

impl From<Region> for (u32, u32) {
    fn from(region: Region) -> Self {
        (region.from, region.to)
    }
}

impl Region {
    pub fn new(from: u32, to: u32) -> Option<Self> {
        (from <= to).then_some(Self { from, to })
    }

    fn from_hunk(old_start: u32, old_count: u32) -> Option<Self> {
        if old_count == 0 {
            Self::new(old_start, old_start)
        } else {
            let from = old_start.checked_sub(1)?;
            Self::new(from, from.checked_add(old_count)?)
        }
    }

    pub fn lines(self) -> LineRange {
        LineRange {
            first_line: self.from.saturating_add(1),
            line_count: self.to - self.from,
        }
    }

    fn unchanged_lines_between(self, other: Self) -> u32 {
        other
            .from
            .saturating_sub(self.to)
            .max(self.from.saturating_sub(other.to))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct LineRange {
    pub first_line: u32,
    pub line_count: u32,
}

impl LineRange {
    pub fn describe(self) -> String {
        match self.line_count {
            0 => format!("new lines before line {}", self.first_line),
            1 => format!("line {}", self.first_line),
            count => format!(
                "lines {} to {}",
                self.first_line,
                self.first_line.saturating_add(count - 1)
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Touched {
    WholeFile,
    Lines(Vec<Region>),
}

impl Touched {
    pub(super) fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Lines(left), Self::Lines(right)) => left.iter().any(|a| {
                right
                    .iter()
                    .any(|b| a.from.max(b.from) < a.to.min(b.to) || a == b)
            }),
            _ => false,
        }
    }

    pub fn from_stored(regions: Option<&str>) -> serde_json::Result<Self> {
        Ok(match regions {
            None => Self::WholeFile,
            Some(text) => match serde_json::from_str::<Vec<Region>>(text)? {
                regions if regions.is_empty() => Self::WholeFile,
                regions => Self::Lines(regions),
            },
        })
    }

    pub fn to_stored(&self) -> serde_json::Result<Option<String>> {
        match self {
            Self::WholeFile => Ok(None),
            Self::Lines(regions) => serde_json::to_string(regions).map(Some),
        }
    }

    pub fn line_ranges(&self) -> Vec<LineRange> {
        match self {
            Self::WholeFile => Vec::new(),
            Self::Lines(regions) => regions.iter().map(|region| region.lines()).collect(),
        }
    }

    pub fn describe(&self, limit: usize) -> String {
        match self {
            Self::WholeFile => "the whole file".into(),
            Self::Lines(regions) => {
                let mut shown: Vec<String> = regions
                    .iter()
                    .take(limit)
                    .map(|region| region.lines().describe())
                    .collect();
                if regions.len() > limit {
                    shown.push(format!("{} more places", regions.len() - limit));
                }
                shown.join(", ")
            }
        }
    }
}

pub fn regions_close(left: &Touched, right: &Touched) -> bool {
    match (left, right) {
        (Touched::Lines(left), Touched::Lines(right)) => left.iter().any(|one| {
            right
                .iter()
                .any(|other| one.unchanged_lines_between(*other) < MARGIN_LINES)
        }),
        _ => true,
    }
}

pub fn is_recordable_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && !path
            .chars()
            .any(|character| is_hidden(character) || matches!(character, '\\' | '"'))
        && path.split('/').count() <= MAX_PATH_SEGMENTS
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".." | ".git"))
}

fn hunk_header(line: &[u8]) -> Option<(u32, u32, u32)> {
    let text = std::str::from_utf8(line.strip_prefix(b"@@ -")?).ok()?;
    let (old, rest) = text.split_once(' ')?;
    let (new, _) = rest.strip_prefix('+')?.split_once(' ')?;
    let count = |range: &str| -> Option<(u32, u32)> {
        match range.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((range.parse().ok()?, 1)),
        }
    };
    let (old_start, old_count) = count(old)?;
    let (_, new_count) = count(new)?;
    Some((old_start, old_count, new_count))
}

fn header_path(line: &[u8], prefix: &[u8]) -> Option<Option<String>> {
    let rest = line.strip_prefix(prefix)?;
    if rest == b"/dev/null" {
        return Some(None);
    }
    let rest = rest.strip_suffix(b"\t").unwrap_or(rest);
    let name = rest.split_first().and_then(|(first, name)| {
        (matches!(first, b'a' | b'b') && name.first() == Some(&b'/')).then(|| &name[1..])
    })?;
    Some(std::str::from_utf8(name).ok().map(str::to_owned))
}

pub fn parse_hunks(diff: &[u8]) -> BTreeMap<String, Touched> {
    let mut files: BTreeMap<String, Touched> = BTreeMap::new();
    let mut old_path: Option<String> = None;
    let mut path: Option<String> = None;
    let (mut old_left, mut new_left) = (0u32, 0u32);
    for line in diff.split(|byte| *byte == b'\n') {
        if old_left > 0 || new_left > 0 {
            match line.first() {
                Some(b'-') => old_left = old_left.saturating_sub(1),
                Some(b'+') => new_left = new_left.saturating_sub(1),
                Some(b' ') => {
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                }
                _ => {}
            }
            continue;
        }
        if line.starts_with(b"diff --git ") {
            old_path = None;
            path = None;
        } else if let Some(found) = header_path(line, b"--- ") {
            old_path = found;
        } else if let Some(found) = header_path(line, b"+++ ") {
            if found.is_none()
                && let Some(old) = &old_path
            {
                files.insert(old.clone(), Touched::WholeFile);
            }
            path = found;
        } else if let Some((old_start, old_count, new_count)) = hunk_header(line) {
            old_left = old_count;
            new_left = new_count;
            let Some(name) = path.as_ref() else { continue };
            let entry = files
                .entry(name.clone())
                .or_insert_with(|| Touched::Lines(Vec::new()));
            match (Region::from_hunk(old_start, old_count), &mut *entry) {
                (Some(region), Touched::Lines(regions)) if regions.len() < MAX_HUNKS_PER_FILE => {
                    regions.push(region)
                }
                _ => *entry = Touched::WholeFile,
            }
        }
    }
    files.retain(|_, touched| !matches!(touched, Touched::Lines(regions) if regions.is_empty()));
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: u32 = 12;

    fn every_region() -> Vec<Region> {
        (0..=LIMIT)
            .flat_map(|from| (from..=LIMIT).map(move |to| Region::new(from, to).unwrap()))
            .collect()
    }

    fn unchanged_lines_counted_one_by_one(left: Region, right: Region) -> u32 {
        (0..LIMIT + 1)
            .filter(|line| {
                (left.to <= *line && *line < right.from) || (right.to <= *line && *line < left.from)
            })
            .count() as u32
    }

    #[test]
    fn two_regions_are_close_exactly_when_fewer_than_the_margin_of_unchanged_lines_separate_them() {
        for left in every_region() {
            for right in every_region() {
                let expected = unchanged_lines_counted_one_by_one(left, right) < MARGIN_LINES;

                let close =
                    regions_close(&Touched::Lines(vec![left]), &Touched::Lines(vec![right]));

                assert_eq!(close, expected, "{left:?} {right:?}");
                assert_eq!(
                    close,
                    regions_close(&Touched::Lines(vec![right]), &Touched::Lines(vec![left]))
                );
            }
        }
    }

    #[test]
    fn regions_that_share_or_touch_a_base_line_are_always_close() {
        for left in every_region() {
            for right in every_region() {
                let shares_a_line = left.from.max(right.from) <= left.to.min(right.to);

                let close =
                    regions_close(&Touched::Lines(vec![left]), &Touched::Lines(vec![right]));

                assert!(!shares_a_line || close, "{left:?} {right:?}");
            }
        }
    }

    #[test]
    fn sets_are_close_when_any_pair_is_close_and_a_whole_file_is_close_to_everything() {
        let regions = every_region();
        for (index, left) in regions.iter().enumerate().step_by(7) {
            for right in regions.iter().skip(index % 5).step_by(11) {
                for third in regions.iter().step_by(13) {
                    let expected = [left, third].iter().any(|one| {
                        regions_close(&Touched::Lines(vec![**one]), &Touched::Lines(vec![*right]))
                    });

                    let close = regions_close(
                        &Touched::Lines(vec![*left, *third]),
                        &Touched::Lines(vec![*right]),
                    );

                    assert_eq!(close, expected);
                    assert!(regions_close(
                        &Touched::WholeFile,
                        &Touched::Lines(vec![*right])
                    ));
                    assert!(regions_close(
                        &Touched::Lines(vec![*right]),
                        &Touched::WholeFile
                    ));
                }
            }
        }
        assert!(regions_close(&Touched::WholeFile, &Touched::WholeFile));
    }

    #[test]
    fn hunks_of_a_zero_context_diff_become_base_regions_by_file() {
        let diff = b"diff --git a/src/one.rs b/src/one.rs\n\
index 1..2 100644\n\
--- a/src/one.rs\n\
+++ b/src/one.rs\n\
@@ -3 +3 @@ fn main()\n\
-old\n\
+new\n\
@@ -10,0 +11,2 @@\n\
+--- a/src/one.rs\n\
+@@ -1 +1 @@\n\
@@ -20,4 +22,0 @@\n\
-a\n\
-b\n\
-c\n\
-d\n\
diff --git a/gone.txt b/gone.txt\n\
deleted file mode 100644\n\
--- a/gone.txt\n\
+++ /dev/null\n\
@@ -1,2 +0,0 @@\n\
-x\n\
-y\n\
diff --git a/my file.txt b/my file.txt\n\
--- a/my file.txt\t\n\
+++ b/my file.txt\t\n\
@@ -0,0 +1 @@\n\
+first\n\
diff --git a/picture.png b/picture.png\n\
Binary files a/picture.png and b/picture.png differ\n";

        let files = parse_hunks(diff);

        assert_eq!(
            files,
            BTreeMap::from([
                ("gone.txt".to_owned(), Touched::WholeFile),
                (
                    "my file.txt".to_owned(),
                    Touched::Lines(vec![Region::new(0, 0).unwrap()])
                ),
                (
                    "src/one.rs".to_owned(),
                    Touched::Lines(vec![
                        Region::new(2, 3).unwrap(),
                        Region::new(10, 10).unwrap(),
                        Region::new(19, 23).unwrap()
                    ])
                ),
            ])
        );
        assert_eq!(
            files["src/one.rs"].describe(8),
            "line 3, new lines before line 11, lines 20 to 23"
        );
    }

    #[test]
    fn a_file_past_the_hunk_cap_counts_as_the_whole_file() {
        let mut diff = b"diff --git a/big.rs b/big.rs\n--- a/big.rs\n+++ b/big.rs\n".to_vec();
        for line in 0..=MAX_HUNKS_PER_FILE {
            diff.extend(format!("@@ -{} +{} @@\n-a\n+b\n", line * 3 + 1, line * 3 + 1).bytes());
        }

        let files = parse_hunks(&diff);

        assert_eq!(files["big.rs"], Touched::WholeFile);
    }

    #[test]
    fn stored_regions_round_trip_and_a_region_that_ends_before_it_starts_is_refused() {
        let touched = Touched::Lines(vec![
            Region::new(4, 9).unwrap(),
            Region::new(12, 12).unwrap(),
        ]);

        let stored = touched.to_stored().unwrap();

        assert_eq!(stored.as_deref(), Some("[[4,9],[12,12]]"));
        assert_eq!(Touched::from_stored(stored.as_deref()).unwrap(), touched);
        assert_eq!(Touched::from_stored(None).unwrap(), Touched::WholeFile);
        assert!(Touched::from_stored(Some("[[9,4]]")).is_err());
    }

    #[test]
    fn only_plain_worktree_relative_paths_are_recordable() {
        for path in ["src/main.rs", "a b/c.txt", "docs/ü.md"] {
            assert!(is_recordable_path(path), "{path}");
        }
        for path in [
            "",
            "/etc/passwd",
            "../outside",
            "src/../x",
            "./x",
            "src//x",
            ".git/config",
            "a/.git/hooks",
            "line\nbreak",
            "quote\"d",
            "back\\slash",
            "src/\u{202e}sr.exe",
            &"x".repeat(MAX_PATH_BYTES + 1),
        ] {
            assert!(!is_recordable_path(path), "{path:?}");
        }
    }

    #[test]
    fn a_path_with_an_invisible_or_format_character_is_refused() {
        for character in [
            '\u{00ad}',
            '\u{061c}',
            '\u{180e}',
            '\u{200b}',
            '\u{200f}',
            '\u{2028}',
            '\u{202e}',
            '\u{2060}',
            '\u{206f}',
            '\u{feff}',
            '\u{fffb}',
            '\u{e007f}',
        ] {
            let path = format!("src/a{character}b.rs");

            assert!(!is_recordable_path(&path), "{:04x}", u32::from(character));
        }
        for character in ['\u{2010}', '\u{2027}', '\u{202f}', '\u{2070}', '\u{fffc}'] {
            assert!(is_recordable_path(&format!("src/a{character}b.rs")));
        }
    }
}
