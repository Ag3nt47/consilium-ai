//! Optional, locally installed Consilium modules.
//!
//! A module is a small manifest in `<data>/modules/<id>/module.json`. It contributes one or more
//! named workflows to the Modules menu. Launching a workflow sends its prompt and any files the
//! person selected through the ordinary conversation engine; the manifest never gets a private
//! process runner or a way around Consilium's approvals.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub(crate) const MANIFEST: &str = "module.json";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_MODULES: usize = 128;
const MAX_ACTIONS: usize = 16;
const MAX_RENDERERS: usize = 8;
const MAX_PROMPT_BYTES: usize = 16 * 1024;
const MAX_RENDERER_DOCUMENT_BYTES: usize = 48 * 1024;
const MINI_SCANNER_MANIFEST: &[u8] =
    include_bytes!("../../examples/modules/angerona-mini-scanner/module.json");
const OPTIMUS_STATUS_ID: &str = "optimus-status";
const OPTIMUS_STATUS_MANIFEST: &[u8] =
    include_bytes!("../builtin-modules/optimus-status.json");
const BUILTIN_MODULES: [(&str, &[u8]); 2] = [
    (crate::module_connectors::ANGERONA_MINI_SCANNER, MINI_SCANNER_MANIFEST),
    (OPTIMUS_STATUS_ID, OPTIMUS_STATUS_MANIFEST),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModuleFiles {
    #[serde(default)]
    pub required: bool,
    #[serde(default = "yes")]
    pub multiple: bool,
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModuleAction {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub prompt: String,
    #[serde(default)]
    pub files: Option<ModuleFiles>,
}

/// A renderer supplied by a module. Its document always runs in a network-blocked sandbox and
/// receives only the selected file bytes through `postMessage`; it never runs in Consilium's
/// document or gains Tauri/process authority. Keeping the document inside the manifest also puts
/// its exact code under the signed module digest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModuleRenderer {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub format: String,
    pub extensions: Vec<String>,
    pub document: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema_version: u32,
    id: String,
    name: String,
    version: String,
    description: String,
    #[serde(default)]
    connector: Option<ManifestConnector>,
    #[serde(default)]
    renderers: Vec<ModuleRenderer>,
    #[serde(default)]
    actions: Vec<ModuleAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ManifestConnector {
    adapter: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InstalledModule {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub builtin: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connector: Option<crate::module_connectors::ConnectorStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<crate::module_packages::InstalledModulePackage>,
    pub renderers: Vec<ModuleRenderer>,
    pub actions: Vec<ModuleAction>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ModuleCatalog {
    pub directory: String,
    pub modules: Vec<InstalledModule>,
    /// A broken folder must not hide the working modules beside it.
    pub issues: Vec<String>,
}

fn yes() -> bool {
    true
}

pub(crate) fn directory() -> Result<PathBuf, String> {
    crate::data_dir()
        .map(|data| data.join("modules"))
        .ok_or_else(|| "Consilium's data folder isn't available".into())
}

#[tauri::command]
pub async fn modules_catalog() -> Result<ModuleCatalog, String> {
    let directory = directory()?;
    tokio::task::spawn_blocking(move || catalog_in(&directory).map(with_builtin_modules))
        .await
        .map_err(|error| error.to_string())?
}

pub(crate) fn with_builtin_modules(mut catalog: ModuleCatalog) -> ModuleCatalog {
    for (id, manifest) in BUILTIN_MODULES {
        if catalog.modules.iter().any(|module| module.id == id) {
            continue;
        }
        match parse_manifest_bytes(manifest, true) {
            Ok(mut module) => {
                module.builtin = true;
                if id == OPTIMUS_STATUS_ID {
                    if let Some(status) = &mut module.connector {
                        status.note = if status.installed {
                            "Consilium reads the local Optimus status."
                        } else {
                            "See GitHub releases for this platform."
                        }.into();
                        status.supported_controls = vec!["inspect-status".into()];
                        status.supported_updates = vec!["Official Optimus GitHub releases".into()];
                    }
                }
                catalog.modules.push(module);
            }
            Err(error) => catalog.issues.push(format!("{id}: {error}")),
        }
    }
    catalog.modules.sort_by(|left, right| left.id.cmp(&right.id));
    catalog
}

fn reserved_builtin_id(id: &str) -> bool {
    BUILTIN_MODULES.iter().any(|(module_id, _)| *module_id == id)
}

pub(crate) fn valid_id(id: &str) -> bool {
    let alphanumeric = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (1..=64).contains(&id.len())
        && id.bytes().next().is_some_and(alphanumeric)
        && id.bytes().last().is_some_and(alphanumeric)
        && id.bytes().all(|byte| alphanumeric(byte) || byte == b'-')
}

pub(crate) fn text(value: &str, label: &str, max_chars: usize, multiline: bool) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("{label} is empty"));
    }
    if value.chars().count() > max_chars {
        return Err(format!("{label} is longer than {max_chars} characters"));
    }
    if value.chars().any(|character| {
        character.is_control() && !(multiline && matches!(character, '\r' | '\n' | '\t'))
    }) {
        return Err(format!("{label} contains an unsupported control character"));
    }
    Ok(value.to_owned())
}

fn extension(value: &str) -> Result<String, String> {
    let value = value.trim().trim_start_matches('.').to_ascii_lowercase();
    if value.is_empty()
        || value.len() > 16
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    {
        return Err(format!("invalid file extension `{value}`"));
    }
    Ok(value)
}

fn validate(mut manifest: Manifest, folder: &str) -> Result<InstalledModule, String> {
    if manifest.schema_version != 1 {
        return Err(format!(
            "unsupported schema_version {}; expected 1",
            manifest.schema_version
        ));
    }
    if !valid_id(&manifest.id) || manifest.id != folder {
        return Err("manifest id must match its lowercase module folder".into());
    }
    manifest.name = text(&manifest.name, "name", 80, false)?;
    manifest.version = text(&manifest.version, "version", 32, false)?;
    manifest.description = text(&manifest.description, "description", 500, true)?;
    let connector = manifest
        .connector
        .map(|mut connector| {
            connector.adapter = text(&connector.adapter, "connector adapter", 64, false)?;
            if !valid_id(&connector.adapter) || !crate::module_connectors::known(&connector.adapter)
            {
                return Err(format!(
                    "unsupported connector adapter `{}`",
                    connector.adapter
                ));
            }
            crate::module_connectors::status(&connector.adapter)
        })
        .transpose()?;
    if manifest.actions.len() > MAX_ACTIONS {
        return Err(format!("actions may contain at most {MAX_ACTIONS} entries"));
    }
    if manifest.renderers.len() > MAX_RENDERERS {
        return Err(format!("renderers may contain at most {MAX_RENDERERS} entries"));
    }
    if manifest.actions.is_empty() && manifest.renderers.is_empty() {
        return Err("a module needs at least one action or sandboxed renderer".into());
    }

    let mut action_ids = HashSet::new();
    for action in &mut manifest.actions {
        if !valid_id(&action.id) || !action_ids.insert(action.id.clone()) {
            return Err(format!(
                "action id `{}` is invalid or duplicated",
                action.id
            ));
        }
        action.name = text(&action.name, "action name", 80, false)?;
        if !action.description.trim().is_empty() {
            action.description = text(&action.description, "action description", 300, true)?;
        }
        action.prompt = action.prompt.trim().to_owned();
        if action.prompt.is_empty()
            || action.prompt.len() > MAX_PROMPT_BYTES
            || action
                .prompt
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\r' | '\n' | '\t'))
        {
            return Err(format!(
                "action `{}` needs a prompt up to {MAX_PROMPT_BYTES} bytes",
                action.id
            ));
        }
        if let Some(files) = &mut action.files {
            if files.extensions.len() > 16 {
                return Err(format!(
                    "action `{}` lists more than 16 file extensions",
                    action.id
                ));
            }
            let mut extensions = HashSet::new();
            files.extensions = files
                .extensions
                .iter()
                .map(|value| extension(value))
                .collect::<Result<Vec<_>, _>>()?;
            files
                .extensions
                .retain(|value| extensions.insert(value.clone()));
        }
    }

    let mut renderer_ids = HashSet::new();
    let mut renderer_extensions = HashSet::new();
    for renderer in &mut manifest.renderers {
        if !valid_id(&renderer.id) || !renderer_ids.insert(renderer.id.clone()) {
            return Err(format!(
                "renderer id `{}` is invalid or duplicated",
                renderer.id
            ));
        }
        renderer.name = text(&renderer.name, "renderer name", 80, false)?;
        if !renderer.description.trim().is_empty() {
            renderer.description = text(
                &renderer.description,
                "renderer description",
                300,
                true,
            )?;
        }
        if renderer.format != "sandboxed-html" {
            return Err(format!(
                "renderer `{}` uses unsupported format `{}`; expected sandboxed-html",
                renderer.id, renderer.format
            ));
        }
        if renderer.extensions.is_empty() || renderer.extensions.len() > 16 {
            return Err(format!(
                "renderer `{}` must list 1 to 16 file extensions",
                renderer.id
            ));
        }
        let mut extensions = HashSet::new();
        renderer.extensions = renderer
            .extensions
            .iter()
            .map(|value| extension(value))
            .collect::<Result<Vec<_>, _>>()?;
        renderer.extensions.retain(|value| extensions.insert(value.clone()));
        for value in &renderer.extensions {
            if !renderer_extensions.insert(value.clone()) {
                return Err(format!(
                    "file extension `{value}` is claimed by more than one renderer in this module"
                ));
            }
        }
        if renderer.document.trim().is_empty()
            || renderer.document.len() > MAX_RENDERER_DOCUMENT_BYTES
        {
            return Err(format!(
                "renderer `{}` needs an inline document up to {MAX_RENDERER_DOCUMENT_BYTES} bytes",
                renderer.id
            ));
        }
    }

    Ok(InstalledModule {
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        description: manifest.description,
        builtin: false,
        connector,
        package: None,
        renderers: manifest.renderers,
        actions: manifest.actions,
    })
}

pub(crate) fn validate_manifest_bytes(bytes: &[u8]) -> Result<InstalledModule, String> {
    parse_manifest_bytes(bytes, false)
}

fn parse_manifest_bytes(bytes: &[u8], builtin: bool) -> Result<InstalledModule, String> {
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(format!("{MANIFEST} exceeds {MAX_MANIFEST_BYTES} bytes"));
    }
    let manifest = serde_json::from_slice::<Manifest>(bytes).map_err(|error| error.to_string())?;
    let folder = manifest.id.clone();
    if !builtin && reserved_builtin_id(&folder) {
        return Err(format!("Module id {folder} is reserved for a built-in module."));
    }
    validate(manifest, &folder)
}

fn read_manifest(path: &Path, folder: &str) -> Result<(InstalledModule, Vec<u8>), String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "{MANIFEST} must be a regular file up to {MAX_MANIFEST_BYTES} bytes"
        ));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(format!("{MANIFEST} exceeds {MAX_MANIFEST_BYTES} bytes"));
    }
    let manifest = serde_json::from_slice::<Manifest>(&bytes).map_err(|error| error.to_string())?;
    Ok((validate(manifest, folder)?, bytes))
}

/// A detected Windows Angerona source checkout is status evidence, not an approved launcher.
/// Restrict the returned catalog without rewriting the installed or signed manifest.
fn restrict_angerona_source_actions(module: &mut InstalledModule) {
    if !module.connector.as_ref().is_some_and(|status| status.angerona_source_only()) {
        return;
    }
    module.actions.retain(|action| action.id == "inspect-status");
    for action in &mut module.actions {
        action.name = "Inspect status".into();
        action.description = "Read the detected source checkout and runtime version evidence.".into();
        action.prompt = "Report the Angerona source checkout status using read-only checks only. Distinguish source version from runtime distribution metadata. Do not launch, stop, install, repair or update Angerona.".into();
        action.files = None;
    }
}

pub(crate) fn catalog_in(directory: &Path) -> Result<ModuleCatalog, String> {
    let mut catalog = manifest_catalog_in(directory)?;
    for module in &mut catalog.modules {
        restrict_angerona_source_actions(module);
    }
    Ok(catalog)
}

/// Package checks compare declarations, including actions hidden by runtime restrictions.
/// Always use `catalog_in` for the workflows available to launch.
pub(crate) fn manifest_catalog_in(directory: &Path) -> Result<ModuleCatalog, String> {
    let mut catalog = ModuleCatalog {
        directory: directory.display().to_string(),
        modules: Vec::new(),
        issues: Vec::new(),
    };
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(catalog),
        Err(error) => return Err(error.to_string()),
    };

    let entries = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    let mut folders = Vec::new();
    for entry in entries {
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            folders.push(entry);
        }
    }
    folders.sort_by_key(|entry| entry.file_name());
    let entry_count = folders.len();
    for entry in folders.into_iter().take(MAX_MODULES) {
        let name = entry.file_name();
        let Some(folder) = name.to_str() else {
            catalog
                .issues
                .push("Ignored a module folder whose name is not valid UTF-8.".into());
            continue;
        };
        if !valid_id(folder) {
            catalog
                .issues
                .push(format!("Ignored invalid module folder `{folder}`."));
            continue;
        }
        if reserved_builtin_id(folder) {
            catalog.issues.push(format!("Ignored {folder}: this module id is reserved."));
            continue;
        }
        match read_manifest(&entry.path().join(MANIFEST), folder) {
            Ok((mut module, bytes)) => {
                match crate::module_packages::verified_installed_metadata(
                    &entry.path(),
                    &module.version,
                    &bytes,
                ) {
                    Ok(pkg) => module.package = pkg,
                    Err(error) => catalog.issues.push(format!("{folder}: {error}")),
                }
                catalog.modules.push(module);
            }
            Err(error) => catalog.issues.push(format!("{folder}: {error}")),
        }
    }
    if entry_count > MAX_MODULES {
        catalog.issues.push(format!(
            "Only the first {MAX_MODULES} module folders were inspected."
        ));
    }
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn temp_directory() -> PathBuf {
        std::env::temp_dir().join(format!("consilium-modules-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn angerona_catalog_limits_only_the_source_checkout_to_read_only_inspection() {
        let manifest: Manifest = serde_json::from_slice(include_bytes!("../../examples/modules/angerona/module.json")).unwrap();
        let mut module = InstalledModule {
            id: manifest.id, name: manifest.name, version: manifest.version, description: manifest.description,
            builtin: false, package: None, actions: manifest.actions, renderers: vec![],
            connector: Some(crate::module_connectors::ConnectorStatus {
                adapter: "angerona".into(), state: "installed".into(), installed: true, running: false,
                version: Some("1.16.1".into()), executable: None,
                supported_controls: vec!["inspect-status".into()], supported_updates: vec![], note: "Source fixture".into(),
            }),
        };
        let original = module.actions.clone();
        let mut protected = module.clone();
        protected.connector.as_mut().unwrap().executable = Some("protected fixture.exe".into());
        restrict_angerona_source_actions(&mut protected);
        assert_eq!(protected.actions, original);
        let mut other = module.clone();
        other.connector.as_mut().unwrap().adapter = "jarvis".into();
        restrict_angerona_source_actions(&mut other);
        assert_eq!(other.actions, original);

        restrict_angerona_source_actions(&mut module);
        assert_eq!(module.actions.len(), 1);
        assert_eq!(module.actions[0].id, "inspect-status");
        assert!(module.actions[0].files.is_none());
        assert!(module.actions[0].prompt.contains("Do not launch, stop, install, repair or update"));
    }

    #[test]
    fn app_catalog_preserves_local_optimus_and_adds_read_only_builtins() {
        let directory = temp_directory();
        for (id, manifest) in BUILTIN_MODULES {
            let shadow = directory.join(id);
            fs::create_dir_all(&shadow).unwrap();
            fs::write(shadow.join(MANIFEST), manifest).unwrap();
            assert!(validate_manifest_bytes(manifest).unwrap_err().contains("reserved"));
        }
        let local = directory.join("optimus");
        fs::create_dir_all(&local).unwrap();
        fs::write(
            local.join(MANIFEST),
            include_bytes!("../../examples/modules/optimus/module.json"),
        ).unwrap();

        let catalog = with_builtin_modules(catalog_in(&directory).unwrap());
        assert_eq!(catalog.modules.len(), 3);
        assert_eq!(catalog.issues.iter().filter(|issue| issue.contains("reserved")).count(), 2);
        let local = catalog.modules.iter().find(|module| module.id == "optimus").unwrap();
        assert!(!local.builtin);
        assert!(local.actions.iter().any(|action| action.id == "open"));
        for (id, _) in BUILTIN_MODULES {
            let module = catalog.modules.iter().find(|module| module.id == id).unwrap();
            assert!(module.builtin);
            assert_eq!(module.actions.len(), 1);
            assert_eq!(module.actions[0].id, "inspect-status");
            let status = module.connector.as_ref().unwrap();
            assert_eq!(status.supported_controls, ["inspect-status"]);
            assert_eq!(status.adapter, if id == OPTIMUS_STATUS_ID { "optimus" } else { id });
            assert!(directory.join(id).join(MANIFEST).is_file());
        }
        assert_eq!(with_builtin_modules(catalog).modules.len(), 3);
        fs::remove_dir_all(directory).unwrap();
    }

    fn manifest(id: &str) -> String {
        format!(
            r#"{{
  "schema_version": 1,
  "id": "{id}",
  "name": "Release readiness",
  "version": "0.1.0",
  "description": "Review a release candidate with the council.",
  "actions": [{{
    "id": "review",
    "name": "Review release",
    "description": "Check the attached release notes.",
    "prompt": "Review the attached release notes and produce a go/no-go checklist.",
    "files": {{ "required": true, "multiple": false, "extensions": [".MD", "txt"] }}
  }}]
}}"#
        )
    }

    #[test]
    fn missing_directory_is_an_empty_catalog() {
        let directory = temp_directory();
        let catalog = catalog_in(&directory).unwrap();
        assert!(catalog.modules.is_empty());
        assert!(catalog.issues.is_empty());
        assert_eq!(catalog.directory, directory.display().to_string());
    }

    #[test]
    fn loads_valid_modules_and_normalizes_file_extensions() {
        let directory = temp_directory();
        let module = directory.join("release-readiness");
        fs::create_dir_all(&module).unwrap();
        fs::write(module.join(MANIFEST), manifest("release-readiness")).unwrap();

        let result = catalog_in(&directory).unwrap();
        fs::remove_dir_all(&directory).unwrap();
        assert!(result.issues.is_empty());
        assert_eq!(result.modules.len(), 1);
        let action = &result.modules[0].actions[0];
        assert_eq!(action.id, "review");
        assert_eq!(action.files.as_ref().unwrap().extensions, ["md", "txt"]);
    }

    #[test]
    fn renderer_only_modules_are_sandboxed_normalized_and_collision_checked() {
        let renderer = serde_json::json!({
            "schema_version": 1,
            "id": "step-preview",
            "name": "STEP Preview",
            "version": "1.0.0",
            "description": "Optional CAD preview.",
            "renderers": [{
                "id": "step",
                "name": "STEP model",
                "format": "sandboxed-html",
                "extensions": [".STEP", "step", "stp"],
                "document": "<!doctype html><script>addEventListener('message', () => {})</script>"
            }]
        });
        let parsed = validate_manifest_bytes(&serde_json::to_vec(&renderer).unwrap()).unwrap();
        assert!(parsed.actions.is_empty());
        assert_eq!(parsed.renderers[0].extensions, ["step", "stp"]);

        let mut unsafe_format = renderer.clone();
        unsafe_format["renderers"][0]["format"] = serde_json::json!("webview");
        assert!(validate_manifest_bytes(&serde_json::to_vec(&unsafe_format).unwrap())
            .unwrap_err()
            .contains("unsupported format"));

        let mut collision = renderer;
        collision["renderers"].as_array_mut().unwrap().push(serde_json::json!({
            "id": "other",
            "name": "Other",
            "format": "sandboxed-html",
            "extensions": ["STEP"],
            "document": "<!doctype html>"
        }));
        assert!(validate_manifest_bytes(&serde_json::to_vec(&collision).unwrap())
            .unwrap_err()
            .contains("claimed by more than one renderer"));
    }

    #[test]
    fn signed_badge_requires_manifest_integrity() {
        let directory = temp_directory();
        let module = directory.join("signed-module");
        fs::create_dir_all(&module).unwrap();
        let original = manifest("signed-module");
        fs::write(module.join(MANIFEST), &original).unwrap();
        let metadata = crate::module_packages::InstalledModulePackage {
            publisher_id: "publisher-a".into(),
            key_id: "key-a".into(),
            signature: None,
            algorithm: "ed25519-sha256".into(),
            manifest_sha256: Sha256::digest(original.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            installed_version: "0.1.0".into(),
            installed_at_ms: 1,
        };
        fs::write(
            module.join(crate::module_packages::PACKAGE_META_FILE),
            serde_json::to_vec_pretty(&metadata).unwrap(),
        )
        .unwrap();

        let verified = catalog_in(&directory).unwrap();
        assert!(verified.issues.is_empty());
        assert!(verified.modules[0].package.is_some());

        let modified = original.replace(
            "Review the attached release notes and produce a go/no-go checklist.",
            "A locally modified prompt must not retain the signed badge.",
        );
        fs::write(module.join(MANIFEST), modified).unwrap();
        let catalog = catalog_in(&directory).unwrap();

        fs::remove_dir_all(&directory).unwrap();
        assert_eq!(catalog.modules.len(), 1);
        assert!(catalog.modules[0].package.is_none());
        assert_eq!(catalog.issues.len(), 1);
        assert!(
            catalog.issues[0].contains("modified"),
            "{:?}",
            catalog.issues
        );
    }

    #[test]
    fn one_broken_module_does_not_hide_a_working_one() {
        let directory = temp_directory();
        for id in ["good", "broken"] {
            fs::create_dir_all(directory.join(id)).unwrap();
        }
        fs::write(directory.join("good").join(MANIFEST), manifest("good")).unwrap();
        fs::write(directory.join("broken").join(MANIFEST), "{ not json").unwrap();

        let result = catalog_in(&directory).unwrap();
        fs::remove_dir_all(&directory).unwrap();
        assert_eq!(
            result
                .modules
                .iter()
                .map(|module| module.id.as_str())
                .collect::<Vec<_>>(),
            ["good"]
        );
        assert_eq!(result.issues.len(), 1);
        assert!(result.issues[0].starts_with("broken:"));
    }

    #[test]
    fn rejects_folder_mismatch_duplicate_actions_and_unknown_fields() {
        let parsed = serde_json::from_str::<Manifest>(&manifest("different")).unwrap();
        assert!(validate(parsed, "folder").unwrap_err().contains("match"));

        let duplicated = manifest("same").replace(
            "]\n}",
            ", {\"id\":\"review\",\"name\":\"Again\",\"prompt\":\"Again\"}]\n}",
        );
        let parsed = serde_json::from_str::<Manifest>(&duplicated).unwrap();
        assert!(validate(parsed, "same").unwrap_err().contains("duplicated"));

        let unknown = manifest("same").replace(
            "\"schema_version\": 1,",
            "\"schema_version\": 1, \"command\": \"oops\",",
        );
        assert!(serde_json::from_str::<Manifest>(&unknown).is_err());
    }

    #[test]
    fn accepts_only_registered_connector_adapters_without_process_fields() {
        let connected = manifest("optimus").replace(
            "\"actions\":",
            "\"connector\": {\"adapter\": \"optimus\"},\n  \"actions\":",
        );
        let parsed = serde_json::from_str::<Manifest>(&connected).unwrap();
        let result = validate(parsed, "optimus").unwrap();
        assert_eq!(result.connector.unwrap().adapter, "optimus");

        let unsupported = connected.replace("\"optimus\"},", "\"fixture\"},");
        let parsed = serde_json::from_str::<Manifest>(&unsupported).unwrap();
        assert!(validate(parsed, "optimus")
            .unwrap_err()
            .contains("unsupported"));

        let executable = connected.replace(
            "\"adapter\": \"optimus\"",
            "\"adapter\": \"optimus\", \"executable\": \"fixture\"",
        );
        assert!(serde_json::from_str::<Manifest>(&executable).is_err());
    }

    #[test]
    fn dot_folders_are_skipped_before_max_modules_limit() {
        let directory = temp_directory();
        fs::create_dir_all(directory.join(".staging-leftover")).unwrap();
        fs::create_dir_all(directory.join(".backup-leftover")).unwrap();
        for index in 0..MAX_MODULES {
            let id = format!("mod-{index:03}");
            let folder = directory.join(&id);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(MANIFEST), manifest(&id)).unwrap();
        }

        let at_limit = catalog_in(&directory).unwrap();
        assert!(at_limit.issues.is_empty(), "{:?}", at_limit.issues);
        assert_eq!(at_limit.modules.len(), MAX_MODULES);

        let extra_id = format!("mod-{MAX_MODULES:03}");
        let extra = directory.join(&extra_id);
        fs::create_dir_all(&extra).unwrap();
        fs::write(extra.join(MANIFEST), manifest(&extra_id)).unwrap();

        let over_limit = catalog_in(&directory).unwrap();
        fs::remove_dir_all(&directory).unwrap();
        assert_eq!(over_limit.modules.len(), MAX_MODULES);
        assert_eq!(
            over_limit.issues,
            vec![format!(
                "Only the first {MAX_MODULES} module folders were inspected."
            )]
        );
    }
}
