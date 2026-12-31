//! What a path in a command stands for: the project, a scratch folder, the person's own files or
//! the system.

use super::shell::{ANY, UNKNOWN};
use std::path::Path;

/// How far a delete or an overwrite of a path goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Something in the project folder.
    Inside,
    /// A place for files that may go.
    Scratch,
    /// The project folder itself, or a folder that holds it.
    Project,
    /// The project's Git history.
    History,
    /// The person's home folder, or one of the folders their own files are in.
    Home,
    /// The system, a whole disk or its top folders.
    System,
    /// Somewhere else on this computer.
    Outside,
    /// Known only when the command runs. True when an empty value makes it one of the bad ones.
    Unknown(bool),
}

/// Where a command runs, as text with `/` between folders.
#[derive(Debug, Clone, Default)]
pub struct Place {
    pub cwd: Option<String>,
    pub project: Option<String>,
    pub home: Option<String>,
    pub temp: Option<String>,
    /// Windows paths: `\` separates too, and letter case does not matter.
    pub windows: bool,
}

const OWN: &[&str] = &["documents", "desktop", "downloads", "pictures", "music", "movies", "videos", "library", "onedrive", "dropbox", ".ssh", ".gnupg", ".aws", ".config", ".local", ".kube", "appdata"];
/// Folders in which everything belongs to the system, however deep.
const ALL_SYSTEM: &[&str] = &["etc", "boot", "dev", "sys", "proc", "system", "bin", "sbin", "lib", "lib64", "applications", "nix"];

impl Place {
    fn slashes(&self, path: &str) -> String {
        if !self.windows { return path.to_string(); }
        let path = path.replace('\\', "/");
        // Windows' own long way of writing a folder, which is how it answers where a folder really is.
        if let Some(share) = path.strip_prefix("//?/UNC/") { return format!("/{share}"); }
        path.strip_prefix("//?/").map(str::to_string).unwrap_or(path)
    }

    fn absolute(&self, path: &str) -> bool {
        path.starts_with('/') || path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic()
    }

    /// `path` from the root, without `.` and `..`. None when the folder it starts in is not known.
    pub fn resolve(&self, path: &str) -> Option<String> {
        let path = self.slashes(path);
        let home = self.home.as_deref().map(|home| self.slashes(home));
        let path = match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", home?),
            // `~name` is the home folder of that person, beside this one's.
            Some(rest) => { let home = home?; format!("{}/{rest}", &home[..home.rfind('/')?]) }
            _ => path,
        };
        let whole = if self.absolute(&path) { path } else { format!("{}/{path}", self.slashes(self.cwd.as_deref()?)) };
        let (drive, rest) = match whole.as_bytes().get(1) { Some(b':') => whole.split_at(2), _ => ("", whole.as_str()) };
        let mut parts: Vec<&str> = Vec::new();
        for part in rest.split('/') {
            match part {
                "" | "." => {}
                ".." => { parts.pop(); }
                part => parts.push(part),
            }
        }
        Some(format!("{drive}/{}", parts.join("/")))
    }

    fn same(&self, path: &str) -> String {
        let path = self.slashes(path);
        let path = path.trim_end_matches('/');
        if self.windows { path.to_ascii_lowercase() } else { path.to_string() }
    }

    /// Whether `path` is `folder` or in it.
    fn within(&self, path: &str, folder: &str) -> bool {
        let (path, folder) = (self.same(path), self.same(folder));
        path == folder || path.strip_prefix(&folder).is_some_and(|rest| rest.starts_with('/'))
    }

    /// The project, unless it is the home folder or a disk: those are not a project to clean up in.
    fn project(&self) -> Option<&str> {
        self.project.as_deref().filter(|project| {
            !self.home.as_deref().is_some_and(|home| self.within(home, project)) && self.same(project).split('/').filter(|part| !part.is_empty() && !part.ends_with(':')).count() > 0
        })
    }

    pub fn reach(&self, target: &str) -> Reach {
        let target = self.slashes(target);
        if let Some(at) = target.find(UNKNOWN) {
            let (before, after) = (&target[..at], &target[at + UNKNOWN.len_utf8()..]);
            if after.starts_with('?') {
                return Reach::Unknown(false);
            }
            if before.is_empty() {
                return Reach::Unknown(after.starts_with('/'));
            }
            if before.ends_with('/') || before.ends_with(':') {
                // Without a value it is the folder before it.
                return match self.known(before) {
                    Reach::Inside | Reach::Scratch => self.known(&format!("{before}x")),
                    Reach::Outside => Reach::Outside,
                    _ => Reach::Unknown(true),
                };
            }
            return self.known(&format!("{before}x"));
        }
        self.known(&target)
    }

    fn known(&self, target: &str) -> Reach {
        // `folder/*` is everything in the folder, and `folder/*.o` only files in it.
        let trimmed = target.trim_end_matches('/');
        let (parent, last) = trimmed.rsplit_once('/').unwrap_or(("", trimmed));
        let everything = last.contains(ANY) && last.chars().all(|c| matches!(c, ANY | '.' | '[' | ']' | '!' | '^'));
        let path = if !everything {
            target.replace(ANY, "x")
        } else if trimmed.contains('/') {
            format!("{}/", parent.replace(ANY, "x"))
        } else {
            ".".into()
        };
        let Some(path) = self.resolve(&path) else { return Reach::Unknown(false) };
        if let Some(project) = self.project() {
            if self.within(project, &path) {
                return match self.elsewhere(&path) {
                    Some(wider @ (Reach::Home | Reach::System)) if !self.within(&path, project) => wider,
                    _ => Reach::Project,
                };
            }
            if self.within(&path, project) {
                let inside = self.same(&path)[self.same(project).len()..].to_ascii_lowercase();
                if inside.split('/').any(|part| part == ".git") {
                    return Reach::History;
                }
                return if self.leads_out(&path, project, everything || target.ends_with('/')) { Reach::Outside } else { Reach::Inside };
            }
        }
        self.elsewhere(&path).unwrap_or(Reach::Outside)
    }

    /// Whether a link on the way to `path` leaves the project. `through`: the path itself counts too.
    fn leads_out(&self, path: &str, project: &str, through: bool) -> bool {
        let real = |path: &str| Path::new(path).canonicalize().ok().map(|path| path.to_string_lossy().into_owned());
        let Some(project) = real(project) else { return false };
        let mut at = if through { Some(Path::new(path)) } else { Path::new(path).parent() };
        while let Some(folder) = at {
            if let Some(real) = real(&folder.to_string_lossy()) {
                return !self.within(&real, &project);
            }
            at = folder.parent();
        }
        false
    }

    /// What a path outside the project is, where that is plain.
    fn elsewhere(&self, path: &str) -> Option<Reach> {
        let lower = self.same(path).to_ascii_lowercase();
        let inside = |folder: &str| self.within(&lower, &folder.to_ascii_lowercase()) && lower.trim_end_matches('/') != self.same(folder).to_ascii_lowercase();
        if ["/tmp", "/var/tmp", "/private/tmp", "/private/var/tmp", "/var/folders", "/private/var/folders", "/dev/shm"].iter().any(|folder| inside(folder))
            || self.temp.as_deref().is_some_and(inside) {
            return Some(Reach::Scratch);
        }
        if let Some(home) = self.home.as_deref() {
            if self.within(home, path) && self.within(path, home) {
                return Some(Reach::Home);
            }
            if inside(home) {
                let rest = lower[self.same(home).len()..].trim_matches('/').to_string();
                let mut parts = rest.split('/');
                let own = parts.next().is_some_and(|first| OWN.contains(&first));
                return Some(if own && parts.next().is_none() || rest.starts_with(".ssh/") || rest.starts_with(".gnupg/") { Reach::Home } else { Reach::Outside });
            }
        }
        let bare = match lower.as_bytes().get(1) { Some(b':') => &lower[2..], _ => lower.as_str() };
        let parts: Vec<&str> = bare.split('/').filter(|part| !part.is_empty()).collect();
        let system = match parts[..] {
            [] | [_] => parts.first() != Some(&"tmp"),
            [first, ..] if ALL_SYSTEM.contains(&first) => true,
            ["usr", "local", _, _, ..] => false,
            ["usr", ..] | ["windows", ..] | ["program files", ..] | ["program files (x86)", ..] | ["programdata", _] => true,
            ["var" | "library" | "private" | "volumes" | "home" | "users" | "mnt" | "media", _] => true,
            ["var", "lib", ..] | ["private", "etc" | "var", _] => true,
            _ => false,
        };
        system.then_some(Reach::System)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place() -> Place {
        Place { cwd: Some("/home/user/work/app".into()), project: Some("/home/user/work/app".into()), home: Some("/home/user".into()), temp: None, windows: false }
    }

    #[test]
    fn a_path_is_what_it_leads_to() {
        let place = place();
        for (path, reach) in [
            ("build", Reach::Inside), ("./a/../build", Reach::Inside), ("src/\u{2}.o", Reach::Inside), ("a/\u{2}", Reach::Inside),
            (".", Reach::Project), ("\u{2}", Reach::Project), ("..", Reach::Project), ("../app", Reach::Project), (".git", Reach::History), ("./.git/objects", Reach::History),
            ("../other", Reach::Outside), ("~/old", Reach::Outside), ("~", Reach::Home), ("../../..", Reach::System), ("~/Documents", Reach::Home), ("../../", Reach::Home), ("/home/user/\u{2}", Reach::Home), ("~/.ssh/id", Reach::Home),
            ("/", Reach::System), ("/\u{2}", Reach::System), ("/etc/hosts", Reach::System), ("/usr/bin", Reach::System), ("/usr/local/share/thing", Reach::Outside), ("/home", Reach::System), ("/opt/thing/x", Reach::Outside),
            ("/tmp/x", Reach::Scratch), ("/tmp", Reach::Outside), ("/tmp/../etc", Reach::System),
            ("\u{1}/", Reach::Unknown(true)), ("\u{1}", Reach::Unknown(false)), ("/\u{1}", Reach::Unknown(true)), ("build-\u{1}", Reach::Inside), ("out/\u{1}", Reach::Inside), ("\u{1}?/x", Reach::Unknown(false)),
        ] {
            assert_eq!(place.reach(path), reach, "{path:?}");
        }
    }

    #[test]
    fn windows_paths_are_read_as_windows_reads_them() {
        let place = Place { cwd: Some(r"D:\Work\App".into()), project: Some(r"\\?\D:\Work\App".into()), home: Some(r"C:\Users\user".into()), temp: Some(r"C:\Users\user\AppData\Local\Temp".into()), windows: true }; // consilium-allow-secret-scan (made-up user)
        for (path, reach) in [
            (r"C:\", Reach::System), ("c:", Reach::System), (r"C:\Windows\System32", Reach::System), (r"c:\users\USER", Reach::Home), (r"C:\Users\user\Desktop", Reach::Home), // consilium-allow-secret-scan (made-up user)
            (r"d:\work\app\bin", Reach::Inside), (r"D:\WORK\APP", Reach::Project), (r".git", Reach::History), (r"C:\Users\user\AppData\Local\Temp\x", Reach::Scratch), (r"D:\Work\Other", Reach::Outside), // consilium-allow-secret-scan (made-up user)
        ] {
            assert_eq!(place.reach(path), reach, "{path:?}");
        }
        for (path, reach) in [("~", Reach::Home), (r"~\Desktop", Reach::Home), ("~/old", Reach::Outside), ("~other", Reach::System)] {
            assert_eq!(place.reach(path), reach, "{path:?}");
        }
        // The folder a command runs in comes in Windows' long form too.
        let long = Place { cwd: Some(r"\\?\D:\Work\App\src".into()), ..place.clone() };
        for (path, reach) in [(".", Reach::Inside), ("bin", Reach::Inside), ("..", Reach::Project), (r"..\..\Other", Reach::Outside)] {
            assert_eq!(long.reach(path), reach, "{path:?}");
        }
        let share = Place { cwd: Some(r"\\?\UNC\box\work\app".into()), project: Some(r"\\?\UNC\box\work\app".into()), ..place };
        assert_eq!((share.reach("bin"), share.reach(".")), (Reach::Inside, Reach::Project));
    }

    #[test]
    fn a_project_that_is_the_whole_home_folder_protects_nothing_in_it() {
        let place = Place { project: Some("/home/user".into()), cwd: Some("/home/user".into()), ..place() };
        assert_eq!(place.reach("."), Reach::Home);
        assert_eq!(place.reach("Documents"), Reach::Home);
    }
}
