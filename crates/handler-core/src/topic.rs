//! Local CTF data ownership. A conversation is one topic, not a project-wide bag of files.
//! Never infer identity from a URL, a display title or a result value.
use crate::workspace::CTF_STANDARD_CATEGORIES;
use crate::{ChatAttachmentItem, ProjectMode, Workspace};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

fn rejected(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

fn check_id(id: &str) -> io::Result<()> {
    if !id.starts_with("run_")
        || !(5..=80).contains(&id.len())
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(rejected("invalid CTF conversation ID"));
    }
    Ok(())
}

fn category(text: &str) -> &'static str {
    // 1. Literal category tokens in the first line take immediate priority.
    for word in text
        .lines()
        .next()
        .unwrap_or("")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .take(10)
    {
        if let Some(&cat) = CTF_STANDARD_CATEGORIES
            .iter()
            .find(|cat| cat.eq_ignore_ascii_case(word))
        {
            return cat;
        }
    }
    // 2. Fallback to deterministic multi-signal CTF classifier (prevents e.g. kyber-drift / modelgate-ai03 -> other).
    let res = crate::classify_ctf_challenge(text, "", &[], None);
    CTF_STANDARD_CATEGORIES
        .iter()
        .copied()
        .find(|&c| c == res.category)
        .unwrap_or("other")
}

fn no_link(p: &Path) -> io::Result<()> {
    match fs::symlink_metadata(p) {
        Ok(m) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 {
                    return Err(rejected("CTF data may not use a reparse point"));
                }
            }
            if m.is_symlink() {
                return Err(rejected("CTF data may not use symlinks"));
            }
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn below(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let mut result = root.to_path_buf();
    for component in relative.components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(s) if !s.to_string_lossy().contains(':') => result.push(s),
            _ => return Err(rejected("path outside this CTF topic")),
        }
        no_link(&result)?;
    }
    Ok(result)
}

fn new_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(data)?;
    f.sync_all()
}

impl Workspace {
    pub fn is_ctf_project(&self) -> bool {
        !self.config().is_standalone && self.config().project_mode == ProjectMode::Ctf
    }

    fn topic_locator(&self, id: &str) -> io::Result<PathBuf> {
        check_id(id)?;
        below(
            self.root(),
            &PathBuf::from(".handler")
                .join("topics")
                .join(format!("{id}.category")),
        )
    }

    /// Unregistered historical sessions stay where they were. Invalid bindings are errors.
    pub fn local_topic(&self, id: &str) -> io::Result<Option<PathBuf>> {
        if !self.is_ctf_project() {
            return Ok(None);
        }
        let locator = self.topic_locator(id)?;
        let cat = match fs::read_to_string(locator) {
            Ok(cat) if CTF_STANDARD_CATEGORIES.contains(&cat.as_str()) => cat,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            _ => return Err(rejected("corrupt CTF topic binding")),
        };
        let root = below(self.root(), &PathBuf::from("challenges").join(cat).join(id))?;
        let meta = below(&root, Path::new(".topic.json"))?;
        let value: serde_json::Value = serde_json::from_slice(&fs::read(meta)?)?;
        if value["id"].as_str() != Some(id) {
            return Err(rejected("CTF topic identity mismatch"));
        }
        Ok(Some(root))
    }

    /// Called only when creating a new local conversation. Old data is never moved or overwritten.
    pub fn register_local_topic(&self, id: &str, title: &str) -> io::Result<()> {
        if !self.is_ctf_project() || self.local_topic(id)?.is_some() {
            return Ok(());
        }
        let cat = category(title);
        let locator = self.topic_locator(id)?;
        fs::create_dir_all(locator.parent().unwrap())?;
        let dir = below(self.root(), &PathBuf::from("challenges").join(cat).join(id))?;
        fs::create_dir_all(dir.parent().unwrap())?;
        // No adoption of a pre-existing folder belonging to somebody else.
        fs::create_dir(&dir)?;
        for sub in ["attachments", "work", "artifacts", "memory", "writeups"] {
            fs::create_dir(dir.join(sub))?;
        }
        new_file(&dir.join("memory/notes.md"), "# 本题笔记\n\n".as_bytes())?;
        let manifest = serde_json::json!({"id":id,"category":cat,"version":1});
        new_file(&dir.join(".topic.json"), manifest.to_string().as_bytes())?;
        new_file(&locator, cat.as_bytes())
    }

    /// Restrict ordinary data reads/writes to this topic. This is not an OS sandbox.
    pub fn topic_file(&self, id: &str, path: &Path) -> io::Result<PathBuf> {
        let root = self.local_topic(id)?.unwrap_or_else(|| self.run_dir(id));
        let base = if root == self.run_dir(id) {
            root.clone()
        } else {
            root.join("work")
        };
        let root = below(
            self.root(),
            root.strip_prefix(self.root())
                .map_err(|_| rejected("invalid root"))?,
        )?;
        let candidate = if path.is_absolute() {
            path.to_owned()
        } else if path.starts_with("challenges") {
            self.root().join(path)
        } else if root != self.run_dir(id)
            && matches!(
                path.components().next(),
                Some(Component::Normal(s))
                    if matches!(
                        s.to_str(),
                        Some("work" | "artifacts" | "attachments" | "memory" | "writeups")
                    )
            )
        {
            // Prevent double-nesting such as `challenges/<cat>/<id>/work/work/...`
            // when a tool passes a topic-relative path already prefixed with `work/`.
            root.join(path)
        } else {
            base.join(path)
        };
        let rel = candidate
            .strip_prefix(&root)
            .map_err(|_| rejected("not a file of this CTF topic"))?;
        if rel.starts_with(".topic.json") {
            return Err(rejected("private topic metadata"));
        }
        below(&root, rel)
    }

    /// Snapshot only attachments explicitly selected for this conversation. Never overwrite originals.
    pub fn bind_local_attachments(
        &self,
        id: &str,
        items: &mut [ChatAttachmentItem],
    ) -> io::Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        let Some(dir) = self.local_topic(id)? else {
            return Ok(());
        };
        let dst = below(&dir, Path::new("attachments"))?;
        for item in items {
            if crate::is_ntfs_ads_name(&item.name) || crate::is_ntfs_ads_name(&item.path) {
                continue;
            }
            let source = Path::new(&item.path);
            let relative = source.strip_prefix(self.root()).unwrap_or(source);
            let path = below(self.root(), relative)?;
            if path.starts_with(&dst) {
                continue;
            }
            if !path.starts_with(self.uploads_dir())
                && !path.starts_with(self.handler_dir().join("pending"))
            {
                return Err(rejected("attachment is not an explicit project upload"));
            }
            let name = path
                .file_name()
                .and_then(|x| x.to_str())
                .ok_or_else(|| rejected("invalid attachment name"))?;
            let (digest, _) = crate::sha256_file_hex(&path)?;
            if !item.sha256.is_empty() && !digest.eq_ignore_ascii_case(&item.sha256) {
                return Err(rejected("attachment changed since selection"));
            }
            let mut target = below(&dst, Path::new(name))?;
            if target.exists() && crate::sha256_file_hex(&target)?.0 != digest {
                target = below(&dst, Path::new(&format!("{}_{name}", &digest[..12])))?;
            }
            if !target.exists() {
                let mut copy = fs::File::open(&path)?;
                let mut out = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)?;
                io::copy(&mut copy, &mut out)?;
                out.sync_all()?;
            }
            if crate::sha256_file_hex(&target)?.0 != digest {
                return Err(rejected("topic attachment integrity check failed"));
            }
            item.path = target
                .strip_prefix(self.root())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_topics_isolate_files_and_preserve_history() {
        let tmp = tempfile::tempdir().unwrap();
        let ws =
            Workspace::init_with_mode(tmp.path(), "local", None, None, ProjectMode::Ctf).unwrap();
        let old = ws.ensure_task_work_dir("run_legacy").unwrap();
        fs::write(old.join("data"), "legacy").unwrap();
        ws.register_local_topic("run_aa", "CTF Web demo").unwrap();
        ws.register_local_topic("run_bb", "CTF Web demo").unwrap();
        let a = ws.local_topic("run_aa").unwrap().unwrap();
        let b = ws.local_topic("run_bb").unwrap().unwrap();
        assert!(a.ends_with("challenges/web/run_aa"));
        assert_ne!(a, b);
        fs::write(a.join("memory/notes.md"), "private").unwrap();
        ws.register_local_topic("run_aa", "misc").unwrap();
        assert_eq!(
            fs::read_to_string(a.join("memory/notes.md")).unwrap(),
            "private"
        );
        assert!(ws.topic_file("run_bb", &a.join("work/data")).is_err());
        assert!(ws.topic_file("run_bb", Path::new("../data")).is_err());
        assert_eq!(
            ws.topic_file("run_aa", Path::new("data")).unwrap(),
            a.join("work/data")
        );
        assert!(ws.register_local_topic("run_../../bad", "web").is_err());
        assert_eq!(fs::read_to_string(old.join("data")).unwrap(), "legacy");
        assert!(ws.local_topic("run_legacy").unwrap().is_none());
        fs::write(ws.uploads_dir().join("note.txt"), "first").unwrap();
        let mut selected = [ChatAttachmentItem {
            path: "attachments/note.txt".into(),
            name: "note.txt".into(),
            sha256: String::new(),
            file_type: "text".into(),
            size_bytes: 5,
            pages: None,
            char_count: None,
            preview: None,
            status: "ready".into(),
        }];
        ws.bind_local_attachments("run_aa", &mut selected).unwrap();
        assert_eq!(
            fs::read_to_string(a.join("attachments/note.txt")).unwrap(),
            "first"
        );
        assert!(ws.bind_local_attachments("run_bb", &mut selected).is_err());
        assert!(!b.join("attachments/note.txt").exists());
        assert!(ws.uploads_dir().join("note.txt").exists());
    }
}
