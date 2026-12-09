// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
//! patch — unified diff parsing and application.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum PatchError {
    Io(io::Error),
    Parse(String),
    Apply(String),
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PatchError::Io(e) => write!(f, "{e}"),
            PatchError::Parse(m) => write!(f, "parse error: {m}"),
            PatchError::Apply(m) => write!(f, "apply failed: {m}"),
        }
    }
}
impl std::error::Error for PatchError {}
impl From<io::Error> for PatchError {
    fn from(e: io::Error) -> Self {
        PatchError::Io(e)
    }
}

#[derive(Debug, Clone)]
pub struct Hunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    /// (tag, text) where tag is ' ', '-', '+'
    pub lines: Vec<(char, String)>,
}

#[derive(Debug, Clone)]
pub struct FilePatch {
    pub old_path: PathBuf,
    pub new_path: PathBuf,
    pub hunks: Vec<Hunk>,
    pub is_new: bool,
    pub is_delete: bool,
    pub is_rename: bool,
}

#[derive(Debug, Clone)]
pub struct Patch {
    pub files: Vec<FilePatch>,
}

/// Parse a unified diff (`--- a/x` / `+++ b/x` / `@@ -a,b +c,d @@`).
pub fn parse(diff: &str) -> Result<Patch, PatchError> {
    let mut files = Vec::new();
    let mut cur: Option<FilePatch> = None;
    let mut cur_hunk: Option<Hunk> = None;
    let mut pending_old: Option<PathBuf> = None;

    fn strip(p: &str) -> PathBuf {
        let p = p.trim();
        let p = p
            .strip_prefix("a/")
            .or_else(|| p.strip_prefix("b/"))
            .unwrap_or(p);
        PathBuf::from(p.split('\t').next().unwrap_or(p))
    }

    for raw in diff.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.starts_with("--- ") {
            // flush previous
            if let Some(mut fp) = cur.take() {
                if let Some(h) = cur_hunk.take() {
                    fp.hunks.push(h);
                }
                files.push(fp);
            }
            pending_old = Some(strip(line.strip_prefix("--- ").unwrap()));
        } else if line.starts_with("+++ ") {
            let old = pending_old.take().unwrap_or_default();
            let new = strip(line.strip_prefix("+++ ").unwrap());
            cur = Some(FilePatch {
                old_path: old.clone(),
                new_path: new.clone(),
                hunks: Vec::new(),
                is_new: old.as_os_str() == "/dev/null" || old.as_os_str().is_empty(),
                is_delete: new.as_os_str() == "/dev/null" || new.as_os_str().is_empty(),
                is_rename: old != new && !old.as_os_str().is_empty() && !new.as_os_str().is_empty(),
            });
            // fix /dev/null handling: strip() won't produce it since it has no a/ prefix
        } else if let Some(rest) = line.strip_prefix("@@ ") {
            if let Some(h) = cur_hunk.take() {
                if let Some(fp) = cur.as_mut() {
                    fp.hunks.push(h);
                }
            }
            let (range, _) = rest.split_once(" @@").unwrap_or((rest, ""));
            let (orng, nrng) = range
                .split_once(' ')
                .ok_or_else(|| PatchError::Parse(format!("bad hunk header: {line}")))?;
            let parse_rng = |s: &str| -> Result<(usize, usize), PatchError> {
                let s = s.trim_start_matches('-').trim_start_matches('+');
                let (a, b) = s.split_once(',').unwrap_or((s, "1"));
                Ok((
                    a.parse()
                        .map_err(|_| PatchError::Parse(format!("bad range {s}")))?,
                    b.parse()
                        .map_err(|_| PatchError::Parse(format!("bad range {s}")))?,
                ))
            };
            let (os, oc) = parse_rng(orng.trim_start_matches('-'))?;
            let (ns, nc) = parse_rng(nrng.trim_start_matches('+'))?;
            cur_hunk = Some(Hunk {
                old_start: os,
                old_count: oc,
                new_start: ns,
                new_count: nc,
                lines: Vec::new(),
            });
        } else if let Some(h) = cur_hunk.as_mut() {
            let mut ch = line.chars();
            match ch.next() {
                Some(c @ (' ' | '-' | '+')) => {
                    h.lines.push((c, ch.as_str().to_string()));
                }
                Some('\\') => {} // "\ No newline at end of file"
                _ => {}
            }
        }
    }
    if let Some(mut fp) = cur.take() {
        if let Some(h) = cur_hunk.take() {
            fp.hunks.push(h);
        }
        files.push(fp);
    }
    if files.is_empty() {
        return Err(PatchError::Parse("no file patches found".into()));
    }
    Ok(Patch { files })
}

/// Apply a parsed patch under `root`. Returns per-file status strings.
pub fn apply(patch: &Patch, root: &Path, dry_run: bool) -> Result<Vec<String>, PatchError> {
    let mut report = Vec::new();
    for fp in &patch.files {
        let target = if fp.is_delete {
            &fp.old_path
        } else {
            &fp.new_path
        };
        let path = root.join(target);
        if fp.is_new {
            let content = build_new(fp)?;
            if !dry_run {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&path, content)?;
            }
            report.push(format!("created {}", path.display()));
            continue;
        }
        if fp.is_delete {
            if !dry_run {
                fs::remove_file(&path)
                    .map_err(|e| PatchError::Apply(format!("{}: {e}", path.display())))?;
            }
            report.push(format!("deleted {}", path.display()));
            continue;
        }
        // modify (possibly rename): source is always old_path — for a
        // rename the file still lives at the old name until we move it
        let src = root.join(&fp.old_path);
        let orig = fs::read_to_string(&src)
            .map_err(|e| PatchError::Apply(format!("cannot read {}: {e}", src.display())))?;
        let patched = apply_hunks(&orig, &fp.hunks, &src)?;
        if !dry_run {
            let dst = root.join(&fp.new_path);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dst, &patched)?;
            if fp.is_rename && fp.old_path != fp.new_path {
                fs::remove_file(&src)
                    .map_err(|e| PatchError::Apply(format!("{}: {e}", src.display())))?;
            }
        }
        report.push(format!("patched {}", fp.new_path.display()));
    }
    Ok(report)
}

fn build_new(fp: &FilePatch) -> Result<String, PatchError> {
    let mut out = String::new();
    for h in &fp.hunks {
        for (tag, text) in &h.lines {
            match tag {
                '+' | ' ' => {
                    out.push_str(text);
                    out.push('\n');
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

/// Apply hunks to `orig` text with offset fuzz (search for context).
fn apply_hunks(orig: &str, hunks: &[Hunk], path: &Path) -> Result<String, PatchError> {
    let mut lines: Vec<String> = orig.lines().map(str::to_string).collect();
    let had_trailing_nl = orig.ends_with('\n') || orig.is_empty();
    let mut delta: isize = 0;
    for h in hunks {
        // expected position (1-based) adjusted by prior hunks
        let want = (h.old_start as isize + delta - 1).max(0) as usize;
        // find best offset: try want, then scan ±fuzz for context match
        let ctx: Vec<&str> = h
            .lines
            .iter()
            .filter(|(t, _)| *t != '+')
            .map(|(_, s)| s.as_str())
            .collect();
        let offset = find_offset(&lines, want, &ctx).ok_or_else(|| {
            PatchError::Apply(format!(
                "{}: hunk @@ -{} does not apply",
                path.display(),
                h.old_start
            ))
        })?;
        // build replacement: walk hunk lines
        let mut repl: Vec<String> = Vec::new();
        let mut consumed = 0usize;
        for (tag, text) in &h.lines {
            match tag {
                ' ' => {
                    repl.push(text.clone());
                    consumed += 1;
                }
                '-' => consumed += 1,
                '+' => repl.push(text.clone()),
                _ => {}
            }
        }
        let _ = consumed;
        lines.splice(offset..offset + count_old(h), repl);
        delta += h.new_count as isize - h.old_count as isize;
    }
    let mut out = lines.join("\n");
    if had_trailing_nl && !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

fn count_old(h: &Hunk) -> usize {
    h.lines
        .iter()
        .filter(|(t, _)| *t == ' ' || *t == '-')
        .count()
}

/// Find where context lines match, starting at `want`, scanning outward
/// up to 100 lines (fuzz).
fn find_offset(lines: &[String], want: usize, ctx: &[&str]) -> Option<usize> {
    if ctx.is_empty() {
        return Some(want.min(lines.len()));
    }
    for delta in 0..=100isize {
        for sign in [1isize, -1] {
            if delta == 0 && sign == -1 {
                continue;
            }
            let pos = want as isize + delta * sign;
            if pos < 0 || pos as usize + ctx.len() > lines.len() {
                continue;
            }
            let p = pos as usize;
            if ctx.iter().enumerate().all(|(i, c)| lines[p + i] == *c) {
                return Some(p);
            }
        }
    }
    None
}

/// Strip `n` leading components from every path (like patch -pN).
pub fn strip_paths(p: &mut Patch, n: usize) {
    for fp in &mut p.files {
        fp.old_path = strip_n(&fp.old_path, n);
        fp.new_path = strip_n(&fp.new_path, n);
    }
}

fn strip_n(p: &Path, n: usize) -> PathBuf {
    p.components().skip(n).collect()
}

/// Apply a patch file from disk under `root`.
pub fn apply_file(
    patch_path: &Path,
    root: &Path,
    dry_run: bool,
    strip: usize,
) -> Result<Vec<String>, PatchError> {
    let data = fs::read_to_string(patch_path)?;
    let mut p = parse(&data)?;
    // default strip 1 handles a/ b/ prefixes; explicit -p overrides
    if strip != 1 {
        strip_paths(&mut p, strip);
    } else {
        // parse already removed a//b/; re-strip nothing
    }
    apply(&p, root, dry_run)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str =
        "--- a/hello.txt\n+++ b/hello.txt\n@@ -1,3 +1,3 @@\n alpha\n-beta\n+gamma\n delta\n";

    #[test]
    fn parse_basic_aaa() {
        let p = parse(DIFF).unwrap();
        assert_eq!(p.files.len(), 1);
        assert_eq!(p.files[0].old_path, PathBuf::from("hello.txt"));
        assert_eq!(p.files[0].hunks.len(), 1);
        assert_eq!(p.files[0].hunks[0].lines.len(), 4);
    }

    #[test]
    fn apply_roundtrip_aaa() {
        let d = std::env::temp_dir().join(format!("spatch{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("hello.txt"), "alpha\nbeta\ndelta\n").unwrap();
        let p = parse(DIFF).unwrap();
        let report = apply(&p, &d, false).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(
            fs::read_to_string(d.join("hello.txt")).unwrap(),
            "alpha\ngamma\ndelta\n"
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn fuzz_offset_aaa() {
        // context appears later than stated start → fuzz finds it
        let d = std::env::temp_dir().join(format!("spatchf{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("f.txt"), "x\nx\nx\nalpha\nbeta\ndelta\n").unwrap();
        let p = parse(DIFF).unwrap();
        apply(&p, &d.join(".."), true).ok(); // dry-run on wrong root ignored
                                             // apply with adjusted paths: patch targets hello.txt; create it fuzzed
        fs::write(d.join("hello.txt"), "pad\npad\nalpha\nbeta\ndelta\n").unwrap();
        apply(&p, &d, false).unwrap();
        assert!(fs::read_to_string(d.join("hello.txt"))
            .unwrap()
            .contains("gamma"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn new_file_aaa() {
        let d = std::env::temp_dir().join(format!("spatchn{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let diff = "--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+one\n+two\n";
        let p = parse(diff).unwrap();
        apply(&p, &d, false).unwrap();
        assert_eq!(fs::read_to_string(d.join("new.txt")).unwrap(), "one\ntwo\n");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rename_moves_and_patches_aaa() {
        // Arrange — diff renames old.txt -> new.txt with a content change
        let d = std::env::temp_dir().join(format!("spatchr{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("old.txt"), "alpha\nbeta\ndelta\n").unwrap();
        let diff = "--- a/old.txt\n+++ b/new.txt\n@@ -1,3 +1,3 @@\n alpha\n-beta\n+gamma\n delta\n";
        let p = parse(diff).unwrap();
        assert!(p.files[0].is_rename);
        // Act
        let report = apply(&p, &d, false).unwrap();
        // Assert — old gone, new has patched content
        assert!(!d.join("old.txt").exists());
        assert_eq!(
            fs::read_to_string(d.join("new.txt")).unwrap(),
            "alpha\ngamma\ndelta\n"
        );
        assert!(report[0].contains("new.txt"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_garbage_aaa() {
        assert!(parse("not a diff\n").is_err());
    }

    #[test]
    fn dry_run_no_write_aaa() {
        let d = std::env::temp_dir().join(format!("spatchd{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("hello.txt"), "alpha\nbeta\ndelta\n").unwrap();
        let p = parse(DIFF).unwrap();
        apply(&p, &d, true).unwrap();
        assert_eq!(
            fs::read_to_string(d.join("hello.txt")).unwrap(),
            "alpha\nbeta\ndelta\n"
        );
        let _ = fs::remove_dir_all(&d);
    }
}
