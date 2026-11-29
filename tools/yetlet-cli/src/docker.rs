//! Opt-in Linux OCI configuration only. No process execution or source export.
use crate::{framework, platform::fs, scaffold};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use toml::Value;

mod delivery;

type Files = Vec<(&'static str, String)>;

/// Write a NEW protected directory using the existing native no-replace adapter.
/// The operator must prepare and verify both named contexts separately.
pub fn generate(manifest: &Path, output: &Path) -> Result<(), String> {
    generate_inner(manifest, output, || {})
}

fn generate_inner(
    manifest: &Path,
    output: &Path,
    after_inspection: impl FnOnce(),
) -> Result<(), String> {
    generate_checked(manifest, output, render, after_inspection)
}

/// Shared cloud inspection, revalidation and native publication boundary.
/// Renderers supply built-in file names only; the writer rejects tree traversal.
pub(crate) fn generate_checked(
    manifest: &Path,
    output: &Path,
    render: impl FnOnce(&Snapshot) -> Result<Files, String>,
    after_inspection: impl FnOnce(),
) -> Result<(), String> {
    fs::ensure_create_supported()?;
    let output = framework::absolute(output)
        .map_err(|_| "output must be nonempty without parent traversal")?;
    let name = output
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("output requires a Unicode directory name")?;
    // Also reject POSIX spellings that become separators on Windows.
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', '\0']) {
        return Err("invalid output directory component".into());
    }
    let parent = output
        .parent()
        .ok_or("output requires an existing protected parent")?;
    let app = fs::open_app(manifest)?;
    let snapshot = inspect(&app)?;
    let files = render(&snapshot)?;
    after_inspection();
    if snapshot != inspect(&app)? {
        return Err("source snapshot changed during generation; nothing written".into());
    }
    fs::create_project(parent, name, &files)
}

#[derive(PartialEq)]
pub(crate) struct Snapshot {
    pub(crate) manifest: Value,
    pub(crate) lock: Vec<u8>,
    main: Vec<u8>,
    pub(crate) sdk: DeliverySdk,
    pub(crate) runtime_settings: bool,
    pub(crate) with_assets: bool,
    with_public_settings: bool,
    selected_frontend: Option<String>,
    app_files: BTreeMap<String, Vec<u8>>,
    inspected_inputs: BTreeMap<String, Vec<u8>>,
}

#[derive(PartialEq)]
pub(crate) enum DeliverySdk {
    Workspace {
        manifest: String,
        files: BTreeMap<String, Vec<u8>>,
    },
    Registry {
        version: String,
        checksum: String,
    },
}

fn parse(bytes: &[u8]) -> Result<Value, String> {
    std::str::from_utf8(bytes)
        .map_err(|_| "input must be UTF-8")?
        .parse()
        .map_err(|_| "input is invalid TOML".into())
}

fn inspect(app: &fs::App) -> Result<Snapshot, String> {
    let root_entries = fs::app_entries(app, false)?;
    if root_entries.iter().any(|n| {
        matches!(
            n.as_str(),
            "build.rs" | ".cargo" | "tests" | "examples" | "benches"
        )
    }) {
        return Err("only the generated cloud app layout is supported; no build scripts, Cargo config or extra targets/sources".into());
    }
    let manifest = parse(&fs::read_app_file(app, "Cargo.toml")?)?;
    let name = manifest
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .ok_or("generated app package name is required")?;
    scaffold::validate_name(name).map_err(str::to_owned)?;
    let dependencies = manifest
        .get("dependencies")
        .ok_or("generated app dependencies are required")?;
    let dependency = dependencies
        .get("yetlet")
        .ok_or("generated framework dependency is required")?;
    let framework_root = dependency.get("path").map(framework_root).transpose()?;
    let runtime_settings = dependency
        .get("features")
        .and_then(Value::as_array)
        .is_some_and(|features| features.iter().any(|f| f.as_str() == Some("config")));
    let with_assets = dependencies.get("serde_json").is_some();
    let selected = if root_entries.iter().any(|p| p == "base.toml") {
        parse(&fs::read_app_file(app, "base.toml")?)?
            .get("cli")
            .is_some()
    } else {
        false
    };
    let registry_version = if framework_root.is_none() {
        if !selected || with_assets || runtime_settings {
            return Err("registry delivery requires the plain generated Web/HTML service".into());
        }
        let version = dependency
            .get("version")
            .and_then(Value::as_str)
            .and_then(|pin| pin.strip_prefix('='))
            .ok_or("registry delivery requires an exact SDK pin")?;
        crate::sdk_version::exact(version)?;
        Some(version)
    } else {
        None
    };
    let frontend = if selected {
        // Inspect the application's public files only; never read backend secrets
        // or redirect generator reads through ambient runtime environment roots.
        let mut frontend = None;
        for profile in ["Development", "Staging", "Production"] {
            let settings =
                crate::settings::load_with_env(app, [("APP_ENVIRONMENT".into(), profile.into())])?;
            if profile == "Production" {
                frontend = Some(settings.vite.root);
            }
        }
        frontend.unwrap()
    } else {
        String::new()
    };
    let frontend_app = if selected && with_assets {
        Some(fs::frontend_directory(app, Path::new(&frontend))?)
    } else {
        None
    };
    let plugin = if with_assets {
        let package = normalize(&fs::read_app_file(
            frontend_app.as_ref().unwrap_or(app),
            "package.json",
        )?)?;
        let mut expected = include_str!("../templates/vite/tailwind-package.json").to_owned();
        if selected {
            expected = expected.replace(
                "\"build\": \"vite build\"",
                "\"build\": \"vite build\",\n    \"dev\": \"vite --config vite.dev.config.mjs\"",
            );
        }
        package == expected
    } else {
        false
    };
    let mut expected = if let Some(version) = registry_version {
        let mut files = scaffold::selected_files_version(name, true, false, false, false, version)?;
        crate::sdk_api::SdkApi::FeatureModules.apply_to_template(&mut files, false)?;
        files
    } else if selected {
        scaffold::selected_files(name, true, runtime_settings, plugin, with_assets)?
    } else {
        let root = framework_root
            .as_deref()
            .ok_or("generated framework path is required")?;
        if with_assets {
            scaffold::vite_files(name, root, true, runtime_settings, plugin)?
        } else if runtime_settings {
            scaffold::config_files(name, root, true)?
        } else {
            scaffold::files(name, root, true)?
        }
    };
    let mut expected_manifest = parse(expected[0].1.as_bytes())?;
    if selected && framework_root.is_some() {
        // The qualified local workspace path is the only permitted override.
        expected_manifest["dependencies"]["yetlet"]
            .as_table_mut()
            .unwrap()
            .insert("path".into(), dependency["path"].clone());
    }
    if manifest != expected_manifest {
        return Err("manifest must match an exact generated cloud profile; edited dependencies, features and layouts are unsupported".into());
    }
    let mut source_names: Vec<_> = expected
        .iter()
        .filter_map(|(p, _)| p.strip_prefix("src/"))
        .collect();
    source_names.sort();
    if fs::app_entries(app, true)? != source_names {
        return Err("only exact generated cloud sources are supported".into());
    }
    let mut app_files = BTreeMap::new();
    let mut inspected_inputs = BTreeMap::new();
    let mut newest_input = std::time::SystemTime::UNIX_EPOCH;
    for (path, text) in expected.drain(..) {
        if matches!(
            path,
            "README.md" | ".gitignore" | ".env.example" | "Cargo.toml"
        ) {
            continue;
        }
        let input_path = if selected {
            path.strip_prefix("frontend/")
                .map(|tail| format!("{}/{tail}", frontend.trim_end_matches('/')))
                .unwrap_or_else(|| path.into())
        } else {
            path.into()
        };
        let (input_app, read_path) = match (frontend_app.as_ref(), path.strip_prefix("frontend/")) {
            (Some(frontend_app), Some(relative)) => (frontend_app, relative),
            _ => (app, path),
        };
        let (bytes, modified) = fs::read_app_input(input_app, read_path)?;
        let matches = if selected
            && matches!(
                path,
                "base.toml" | "development.toml" | "staging.toml" | "production.toml"
            ) {
            public_settings_match(&bytes, text.as_bytes())?
        } else {
            normalize(&bytes)? == normalize(text.as_bytes())?
        };
        if !matches {
            return Err("cloud source/public config contract is unverified; only exact generated public inputs are supported".into());
        }
        newest_input = newest_input.max(modified);
        if path.starts_with("src/") || path.ends_with(".toml") {
            app_files.insert(path.into(), bytes.clone());
        }
        inspected_inputs.insert(input_path, bytes);
    }
    let main = app_files
        .remove("src/main.rs")
        .ok_or("missing generated main")?;
    if with_assets {
        app_files.extend(delivery::assets(
            frontend_app.as_ref().unwrap_or(app),
            newest_input,
        )?);
    }
    let lock = fs::read_app_file(app, "Cargo.lock")?;
    crate::app::validate_lock(&parse(&lock)?)?;
    let sdk = if let Some(root) = framework_root {
        let (manifest, files) = inspect_framework(&root)?;
        DeliverySdk::Workspace { manifest, files }
    } else {
        let version = registry_version.ok_or("missing registry SDK version")?;
        let receipt_path = ".yetlet/sdk-resolution.json";
        let bytes = fs::read_app_file(app, receipt_path)?;
        let receipt: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| "invalid SDK resolution receipt")?;
        let sdk = &receipt["sdk"];
        let package = sdk["packages"]
            .as_array()
            .filter(|packages| packages.len() == 1)
            .and_then(|packages| packages.first())
            .ok_or("expected one resolved registry SDK")?;
        if receipt["schema"] != 1
            || receipt["startup_profile"] != "web-service"
            || receipt["cargo_lock_sha256"] != digest(&lock)
            || sdk["registry"] != crate::sdk_version::REGISTRY
            || sdk["template"] != "native"
            || sdk["version"] != version
            || package["name"] != "yetlet"
        {
            return Err("generated Web service, SDK receipt and Cargo.lock must agree".into());
        }
        let checksum = package["checksum"]
            .as_str()
            .ok_or("missing resolved SDK checksum")?
            .to_owned();
        inspected_inputs.insert(receipt_path.into(), bytes);
        DeliverySdk::Registry {
            version: version.into(),
            checksum,
        }
    };
    Ok(Snapshot {
        manifest,
        lock,
        main,
        sdk,
        runtime_settings,
        with_assets,
        with_public_settings: runtime_settings || selected,
        selected_frontend: selected.then_some(frontend),
        app_files,
        inspected_inputs,
    })
}

// Runtime public tables retain the established exact generated values. Only the
// declared CLI namespace may vary, after all profiles passed the strict loader.
fn public_settings_match(actual: &[u8], expected: &[u8]) -> Result<bool, String> {
    let mut actual = parse(actual)?;
    let mut expected = parse(expected)?;
    actual
        .as_table_mut()
        .ok_or("public settings must be a table")?
        .remove("cli");
    expected
        .as_table_mut()
        .ok_or("public settings must be a table")?
        .remove("cli");
    Ok(actual == expected)
}

fn normalize(bytes: &[u8]) -> Result<String, String> {
    std::str::from_utf8(bytes)
        .map(|s| s.replace("\r\n", "\n"))
        .map_err(|_| "generated source must be UTF-8".into())
}

fn framework_root(value: &Value) -> Result<PathBuf, String> {
    let path = Path::new(value.as_str().ok_or("invalid framework path")?);
    if !path.is_absolute() {
        return Err("generated framework dependency must be absolute".into());
    }
    let path = framework::absolute(path).map_err(|_| "unsafe framework dependency path")?;
    let parent = path.parent().ok_or("missing framework root")?;
    if path.file_name() != Some("yetlet".as_ref()) || parent.file_name() != Some("crates".as_ref())
    {
        return Err("unsupported framework dependency layout".into());
    }
    Ok(parent.parent().ok_or("missing framework root")?.to_owned())
}

fn read_framework(root: &Path, relative: &str) -> Result<Vec<u8>, String> {
    fs::read_framework(&root.join(relative))
        .map_err(|_| "framework input is missing, oversized or unsafe".into())
}

fn inspect_framework(root: &Path) -> Result<(String, BTreeMap<String, Vec<u8>>), String> {
    let manifest = parse(&read_framework(root, "Cargo.toml")?)?;
    let workspace = manifest
        .get("workspace")
        .ok_or("framework workspace is required")?;
    let baseline = framework::workspace_baseline();
    let baseline = &baseline["workspace"];
    if workspace.get("resolver").and_then(Value::as_str) != Some("3")
        || workspace.get("package") != baseline.get("package")
        || workspace.get("dependencies") != baseline.get("dependencies")
    {
        return Err("unsupported framework workspace inheritance".into());
    }
    let mut minimal: Value = "[workspace]\nresolver='3'\nmembers=['crates/yetlet']\n"
        .parse()
        .unwrap();
    let table = minimal["workspace"].as_table_mut().unwrap();
    table.insert("package".into(), workspace["package"].clone());
    table.insert("dependencies".into(), workspace["dependencies"].clone());
    Ok((
        toml::to_string(&minimal).map_err(|_| "cannot render minimal workspace")?,
        crate::framework_source::collect(root)?,
    ))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn inventory(files: &BTreeMap<String, Vec<u8>>) -> serde_json::Value {
    serde_json::Value::Object(
        files
            .iter()
            .map(|(name, bytes)| {
                (
                    name.clone(),
                    serde_json::json!({"sha256": digest(bytes), "bytes": bytes.len()}),
                )
            })
            .collect(),
    )
}

fn export_ignore(names: impl Iterator<Item = String>) -> String {
    let mut rules = std::collections::BTreeSet::new();
    rules.insert("!.dockerignore".to_owned());
    for name in names {
        let path = Path::new(&name);
        let mut parents = path.parent();
        while let Some(parent) = parents {
            if !parent.as_os_str().is_empty() {
                rules.insert(format!("!{}/", parent.to_str().unwrap()));
            }
            parents = parent.parent();
        }
        rules.insert(format!("!{name}"));
    }
    format!("**\n{}\n", rules.into_iter().collect::<Vec<_>>().join("\n"))
}

fn render(snapshot: &Snapshot) -> Result<Files, String> {
    if snapshot.with_public_settings || snapshot.with_assets {
        crate::compose::validate_lock(snapshot)?;
    }
    let mut overlay = snapshot.manifest.clone();
    if matches!(snapshot.sdk, DeliverySdk::Workspace { .. }) {
        overlay["dependencies"]["yetlet"]["path"] = "/work/yetlet/crates/yetlet".into();
    }
    let overlay = toml::to_string(&overlay).map_err(|_| "cannot render app overlay")?;
    // Verify that serialization preserved everything except the qualified workspace path.
    let mut roundtrip: Value = overlay.parse().map_err(|_| "cannot parse app overlay")?;
    if matches!(snapshot.sdk, DeliverySdk::Workspace { .. }) {
        roundtrip["dependencies"]["yetlet"]["path"] =
            snapshot.manifest["dependencies"]["yetlet"]["path"].clone();
    }
    if roundtrip != snapshot.manifest {
        return Err("app overlay changed unsupported semantics".into());
    }
    let name = snapshot.manifest["package"]["name"].as_str().unwrap();
    let dockerfile = delivery::dockerfile(snapshot, name);
    let mut app = BTreeMap::from([
        ("Cargo.lock".into(), snapshot.lock.clone()),
        ("src/main.rs".into(), snapshot.main.clone()),
    ]);
    app.extend(snapshot.app_files.clone());
    let app_ignore = export_ignore(app.keys().cloned());
    app.insert(".dockerignore".into(), app_ignore.as_bytes().to_vec());
    let mut files = vec![
        ("Dockerfile", dockerfile),
        (
            ".dockerignore",
            "**\n!Dockerfile\n!cargo-overlay/\n!cargo-overlay/Cargo.toml\n".into(),
        ),
        ("cargo-overlay/Cargo.toml", overlay),
    ];
    let framework_inventory = if let DeliverySdk::Workspace {
        manifest,
        files: sources,
    } = &snapshot.sdk
    {
        let mut framework = sources.clone();
        framework.insert("Cargo.toml".into(), manifest.as_bytes().to_vec());
        let ignore = export_ignore(framework.keys().cloned());
        framework.insert(".dockerignore".into(), ignore.as_bytes().to_vec());
        files.push(("framework-workspace.toml", manifest.clone()));
        files.push(("app-src.dockerignore", app_ignore));
        files.push(("yetlet-src.dockerignore", ignore));
        Some(inventory(&framework))
    } else {
        files.push(("app-src.dockerignore", app_ignore));
        None
    };
    files.push((
        "README.md",
        if matches!(snapshot.sdk, DeliverySdk::Registry { .. }) {
            include_str!("../templates/docker/REGISTRY-SERVICE.md").replace("@NAME@", name)
        } else if snapshot.selected_frontend.is_some() {
            include_str!("../templates/docker/SELECTED-DELIVERY.md").replace("@NAME@", name)
        } else if snapshot.runtime_settings || snapshot.with_assets {
            include_str!("../templates/docker/DELIVERY.md").replace("@NAME@", name)
        } else {
            include_str!("../templates/docker/README.md").replace("@NAME@", name)
        },
    ));
    let generated: BTreeMap<String, Vec<u8>> = files
        .iter()
        .map(|(p, v)| ((*p).into(), v.as_bytes().to_vec()))
        .collect();
    let mut contexts = serde_json::json!({
        "schema_version": 1,
        "target": "linux/amd64",
        "default_context": inventory(&BTreeMap::from([
            ("Dockerfile".into(), generated["Dockerfile"].clone()),
            ("cargo-overlay/Cargo.toml".into(), generated["cargo-overlay/Cargo.toml"].clone()),
            (".dockerignore".into(), generated[".dockerignore"].clone()),
        ])),
        "app-src": inventory(&app),
        "generated_files_except_inventory": inventory(&generated),
    });
    if let Some(framework) = framework_inventory {
        contexts["yetlet-src"] = framework;
    }
    if let Some(frontend) = &snapshot.selected_frontend {
        let source_paths: BTreeMap<_, _> = app
            .keys()
            .filter(|path| path.as_str() != ".dockerignore")
            .map(|path| {
                let source = if snapshot.with_assets && path.starts_with("dist/") {
                    format!("{}/{path}", frontend.trim_end_matches('/'))
                } else {
                    path.clone()
                };
                (path.clone(), source)
            })
            .collect();
        contexts["app-src-source-paths"] =
            serde_json::to_value(source_paths).map_err(|_| "cannot render app source mapping")?;
    }
    files.push((
        "build-context-inventory.json",
        format!(
            "{}\n",
            serde_json::to_string_pretty(&contexts).map_err(|_| "cannot render inventory")?
        ),
    ));
    Ok(files)
}

#[cfg(test)]
mod tests;
