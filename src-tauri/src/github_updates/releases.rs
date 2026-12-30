//! Pick the newest eligible stable release. File changes restart a durable hold,
//! even if a repository reuses an old tag and an old publication timestamp.
use super::*;
use remote::{Download, Release, HOLD};

#[derive(Serialize, Deserialize)]
pub(super) struct Observation {
    first: String,
    current: String,
    since: u64,
    replaced: bool,
}

impl Observation {
    fn observe(&mut self, download: &Download, at: u64) {
        if self.current != download.digest {
            self.since = at.max(self.since);
            self.current.clone_from(&download.digest);
            self.replaced = true;
        }
        self.since = self.since.max(download.timestamp);
    }
}

pub(super) struct Candidate {
    pub tag: String,
    pub next: Version,
    pub download: Download,
}

fn versions(releases: Vec<Release>, tool: Option<&catalogue::Tool>) -> Vec<(Version, Release)> {
    let mut candidates: Vec<_> = releases
        .into_iter()
        .filter_map(|r| {
            let v = match tool {
                Some(t) => catalogue::release_version(&t.id, &r.tag_name)?,
                None => version(&r.tag_name).ok()?,
            };
            Some((v, r))
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp_precedence(&a.0));
    candidates
}

async fn asset(
    github: &Github,
    row: &Row,
    tool: Option<&catalogue::Tool>,
    r: &Release,
    next: &Version,
) -> Result<Download, String> {
    if let Some(tool) = tool {
        if tool.id == "rea" {
            let file = github.rea(&next.to_string(), r).await?;
            catalogue::select(tool, &r.tag_name, std::slice::from_ref(&file.name))?;
            return Ok(file);
        }
        let names: Vec<_> = r.assets.iter().map(|a| a.name.clone()).collect();
        let name = catalogue::select(tool, &r.tag_name, &names)?;
        return r.asset(&row.repo, &name, false);
    }
    let name = row.path.replace("{version}", &next.to_string());
    r.asset(&row.repo, &name, row.kind == "module")
}

impl Check<'_> {
    pub(super) async fn candidate(
        &mut self,
        row: &mut Row,
        tool: Option<&catalogue::Tool>,
        source: &inventory::Link,
    ) -> Result<Option<Candidate>, String> {
        let installed = match tool {
            Some(tool) => Some(
                catalogue::installed_version(&tool.id, &row.installed)
                    .ok_or("Cannot verify the installed version. No changes made.")?,
            ),
            None if row.kind == "project" && row.installed.is_empty() => None,
            None => Some(version(&row.installed)?),
        };
        let releases = versions(self.github.releases(&row.repo).await?, tool);
        row.latest = releases
            .first()
            .ok_or("No supported stable releases.")?
            .1
            .tag_name
            .clone();
        let at = now();
        let prefix = format!("{}:", row.id);
        let mut choice = None;
        for (next, release) in releases {
            if installed.as_ref().is_some_and(|old| !newer(&next, old)) {
                break;
            }
            let mut download = asset(self.github, row, tool, &release, &next).await?;
            if row.kind != "module" {
                let key = format!("{prefix}{}:{}:{next}", source.pin.0, source.pin.1);
                let previous =
                    self.settings
                        .observations
                        .entry(key)
                        .or_insert_with(|| Observation {
                            first: download.digest.clone(),
                            current: download.digest.clone(),
                            since: download.timestamp,
                            replaced: false,
                        });
                previous.observe(&download, at);
                download.timestamp = previous.since;
                let until = previous.since.saturating_add(HOLD);
                let replaced = previous.replaced;
                // Persist before looking at the next release. A failed later request
                // or an interrupted check must not lose a newly detected swap.
                self.settings.save(self.data)?;
                if at < until {
                    if row.wait_until == 0 || replaced && !row.replaced {
                        row.wait_version.clone_from(&release.tag_name);
                        row.wait_until = until;
                        row.replaced = replaced;
                    }
                    continue;
                }
            }
            row.latest.clone_from(&release.tag_name);
            choice = Some(Candidate {
                tag: release.tag_name,
                next,
                download,
            });
            break;
        }
        // Retain evidence for held files even if a release is temporarily withdrawn.
        // Discard observations at or below the installed version only.
        if let Some(installed) = installed {
            self.settings.observations.retain(|key, _| {
                !key.starts_with(&prefix)
                    || key
                        .rsplit(':')
                        .next()
                        .and_then(|s| version(s).ok())
                        .is_some_and(|v| newer(&v, &installed))
            });
        }
        if choice.is_none() {
            if row.wait_until > 0 {
                row.note(
                    "waiting",
                    "Checksum only. No newer release has finished its 72-hour wait.",
                );
            } else if row.kind == "project" {
                row.note(
                    "current",
                    format!("Current managed file at {}", source.location),
                );
            } else {
                row.note("current", "No newer stable release.");
            }
        }
        Ok(choice)
    }
}
