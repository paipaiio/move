use anyhow::Result;
use move_core::manifest::{ItemCategory, PackageItem};
use move_core::provider::{Provider, ScanOutput};
use move_core::runner::run_capture;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Extracts ONLY top-level (in-degree == 0) Python packages by reading
/// `*.dist-info/METADATA` directly and computing the dependency graph.
/// This eliminates transitive noise produced by naive `pip freeze`.
pub struct PipTopLevelProvider;

#[derive(Debug, Clone)]
pub struct DistMetadata {
    pub raw_name: String,
    pub norm_name: String,
    pub version: String,
    pub requires: Vec<String>,
    /// Contents of the dist-info `INSTALLER` file (e.g. `pip`, `uv`, `conda`), lowercased.
    pub installer: Option<String>,
}

const BOOTSTRAP_PACKAGES: &[&str] = &[
    "pip",
    "setuptools",
    "wheel",
    "distribute",
    "pkg-resources",
    "pip-tools",
];

impl Provider for PipTopLevelProvider {
    fn id(&self) -> &'static str {
        "pip-top"
    }

    fn display_name(&self) -> &'static str {
        "Python 全局包 (依赖图去噪顶层包)"
    }

    fn category(&self) -> ItemCategory {
        ItemCategory::PythonPackage
    }

    fn is_available(&self) -> bool {
        find_python_exe().is_some()
    }

    fn scan(&self) -> Result<ScanOutput> {
        let mut out = ScanOutput::default();
        let Some(python_exe) = find_python_exe() else {
            return Ok(out);
        };

        let site_dirs = discover_site_packages(&python_exe)?;
        if site_dirs.is_empty() {
            return Ok(out);
        }

        let mut all_dists: HashMap<String, DistMetadata> = HashMap::new();
        for dir in &site_dirs {
            for dist in scan_site_packages_dir(dir) {
                all_dists.entry(dist.norm_name.clone()).or_insert(dist);
            }
        }

        let total_installed = all_dists.len();
        let top_level = compute_top_level(&all_dists);
        let filtered_count = total_installed.saturating_sub(top_level.len());

        for dist in top_level {
            let mut meta = BTreeMap::new();
            meta.insert("graph_total".into(), total_installed.to_string());
            meta.insert("graph_filtered".into(), filtered_count.to_string());
            out.items.push(PackageItem {
                name: dist.raw_name,
                canonical_id: None,
                provider: self.id().into(),
                category: self.category(),
                version: Some(dist.version),
                meta,
                target_overrides: BTreeMap::new(),
                selected: true,
                note: Some(format!(
                    "依赖图顶层包（已自动过滤 {filtered_count} 个依赖、基础包或由 conda 等其他工具管理的包）"
                )),
            });
        }

        Ok(out)
    }
}

fn find_python_exe() -> Option<String> {
    let candidates: &[&str] = if cfg!(target_os = "windows") {
        &["python", "python3"]
    } else {
        &["python3", "python"]
    };

    for &cand in candidates {
        if let Ok(path) = which::which(cand) {
            // Skip Windows Microsoft Store stub executables that open the Store instead of running Python
            if cfg!(target_os = "windows")
                && path
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("windowsapps")
            {
                continue;
            }
            return Some(path.to_string_lossy().to_string());
        }
    }
    None
}

fn discover_site_packages(python_exe: &str) -> Result<Vec<PathBuf>> {
    let script = r#"import json, site
paths = []
try:
    paths.extend(site.getsitepackages())
except Exception:
    pass
try:
    up = site.getusersitepackages()
    if up:
        paths.append(up)
except Exception:
    pass
print(json.dumps(paths))"#;

    let res = run_capture(python_exe, &["-c", script])?;
    if !res.success {
        return Ok(Vec::new());
    }
    let raw_paths: Vec<String> = serde_json::from_str(res.stdout.trim()).unwrap_or_default();
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    for p in raw_paths {
        let pb = PathBuf::from(p);
        if pb.is_dir() && seen.insert(pb.clone()) {
            dirs.push(pb);
        }
    }
    Ok(dirs)
}

pub fn scan_site_packages_dir(dir: &Path) -> Vec<DistMetadata> {
    let mut results = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return results;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !fname.ends_with(".dist-info") {
            continue;
        }
        let meta_path = path.join("METADATA");
        if let Ok(content) = std::fs::read_to_string(&meta_path) {
            if let Some(mut meta) = parse_metadata(&content) {
                meta.installer = std::fs::read_to_string(path.join("INSTALLER"))
                    .ok()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty());
                results.push(meta);
            }
        }
    }
    results
}

/// PEP 503 package name normalization: lowercase and collapse `[._-]+` into `-`.
pub fn normalize_pep503(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch == '-' || ch == '_' || ch == '.' {
            if !prev_dash && !out.is_empty() {
                out.push('-');
                prev_dash = true;
            }
        } else {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn parse_metadata(content: &str) -> Option<DistMetadata> {
    let mut raw_name = None;
    let mut version = String::new();
    let mut requires = Vec::new();

    for line in content.lines() {
        // In RFC 822 / PEP 566 METADATA, only a truly empty line terminates headers;
        // lines with leading whitespace (even whitespace-only lines inside License:) are continuations.
        if line.trim_end_matches('\r').is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        if let Some(val) = line.strip_prefix("Name:") {
            raw_name = Some(val.trim().to_string());
        } else if let Some(val) = line.strip_prefix("Version:") {
            version = val.trim().to_string();
        } else if let Some(val) = line.strip_prefix("Requires-Dist:") {
            if let Some(dep) = parse_requires_dist(val.trim()) {
                requires.push(dep);
            }
        }
    }

    let raw_name = raw_name?;
    let norm_name = normalize_pep503(&raw_name);
    if norm_name.is_empty() {
        return None;
    }

    Some(DistMetadata {
        raw_name,
        norm_name,
        version,
        requires,
        installer: None,
    })
}

/// Extracts the normalized dependency name from a `Requires-Dist` header,
/// skipping optional `extra == ...` dependencies so they don't hide real top-level installs.
fn parse_requires_dist(spec: &str) -> Option<String> {
    let (pkg_part, marker_part) = match spec.split_once(';') {
        Some((p, m)) => (p.trim(), Some(m.trim())),
        None => (spec.trim(), None),
    };

    if let Some(marker) = marker_part {
        if marker.contains("extra ==") || marker.contains("extra==") {
            return None;
        }
    }

    let name_end = pkg_part
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_' && c != '.')
        .unwrap_or(pkg_part.len());
    let name = &pkg_part[..name_end];
    let norm = normalize_pep503(name);
    if norm.is_empty() {
        None
    } else {
        Some(norm)
    }
}

/// Installers whose packages the user put there with a pip-compatible command.
/// Anything else (`conda`, `debian`, `rpm`, ...) is owned by another package manager:
/// it comes back with that manager (e.g. conda env rebuild), never through `pip install`.
const PIP_INSTALLERS: &[&str] = &["pip", "uv", "poetry", "pdm"];

/// True when the dist was installed by pip (or an equivalent front-end), or carries no marker.
pub fn is_pip_installed(meta: &DistMetadata) -> bool {
    match meta.installer.as_deref() {
        None => true,
        Some(installer) => PIP_INSTALLERS.contains(&installer),
    }
}

/// Computes in-degree == 0 top-level packages (excluding bootstrap noise and packages
/// owned by another package manager such as conda). The dependency graph still counts
/// every dist, so dependencies of conda-owned packages never surface as top-level.
pub fn compute_top_level(all_dists: &HashMap<String, DistMetadata>) -> Vec<DistMetadata> {
    let mut required_by_others: HashSet<String> = HashSet::new();
    for (pkg_norm, meta) in all_dists {
        for dep in &meta.requires {
            if dep != pkg_norm {
                required_by_others.insert(dep.clone());
            }
        }
    }

    let mut top: Vec<DistMetadata> = all_dists
        .values()
        .filter(|meta| {
            !BOOTSTRAP_PACKAGES.contains(&meta.norm_name.as_str())
                && !required_by_others.contains(&meta.norm_name)
                && is_pip_installed(meta)
        })
        .cloned()
        .collect();

    top.sort_by(|a, b| a.norm_name.cmp(&b.norm_name));
    top
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_only_top_level_packages_from_dependency_graph() {
        let requests = parse_metadata(
            "Metadata-Version: 2.1\nName: requests\nVersion: 2.32.3\nRequires-Dist: urllib3 (<3,>=1.21.1)\nRequires-Dist: certifi (>=2017.4.17)\nRequires-Dist: pytest ; extra == \"dev\"\n\nBody",
        )
        .unwrap();
        let urllib3 =
            parse_metadata("Metadata-Version: 2.1\nName: urllib3\nVersion: 2.2.2\n").unwrap();
        let certifi =
            parse_metadata("Metadata-Version: 2.1\nName: certifi\nVersion: 2024.7.4\n").unwrap();
        let pytest =
            parse_metadata("Metadata-Version: 2.1\nName: pytest\nVersion: 8.3.2\n").unwrap();
        let pip = parse_metadata("Metadata-Version: 2.1\nName: pip\nVersion: 24.2\n").unwrap();

        let mut map = HashMap::new();
        for d in [requests, urllib3, certifi, pytest, pip] {
            map.insert(d.norm_name.clone(), d);
        }

        let top = compute_top_level(&map);
        let names: Vec<_> = top.into_iter().map(|d| d.norm_name).collect();
        // urllib3 & certifi are transitive deps of requests -> filtered out
        // pip is bootstrap noise -> filtered out
        // pytest was only an optional extra of requests -> stays as top-level!
        assert_eq!(names, vec!["pytest", "requests"]);
    }

    #[test]
    fn skips_packages_owned_by_conda_or_system_package_managers() {
        let dir = std::env::temp_dir().join(format!("move-pip-installer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |name: &str, version: &str, installer: Option<&str>, requires: &[&str]| {
            let d = dir.join(format!("{name}-{version}.dist-info"));
            std::fs::create_dir_all(&d).unwrap();
            let mut meta = format!("Metadata-Version: 2.1\nName: {name}\nVersion: {version}\n");
            for r in requires {
                meta.push_str(&format!("Requires-Dist: {r}\n"));
            }
            std::fs::write(d.join("METADATA"), meta).unwrap();
            if let Some(i) = installer {
                std::fs::write(d.join("INSTALLER"), format!("{i}\n")).unwrap();
            }
        };
        // conda base internals
        write("libmambapy", "2.9.0", Some("conda"), &[]);
        write(
            "conda-libmamba-solver",
            "26.10.0",
            Some("conda"),
            &["libmambapy"],
        );
        write("PySocks", "1.7.1", Some("conda"), &[]);
        // distro-managed
        write("python-apt", "2.7.7", Some("debian"), &[]);
        // user-installed
        write("pandas", "3.1.1", Some("pip"), &["numpy"]);
        write("numpy", "2.4.0", Some("conda"), &[]);
        write("httpx", "0.28.1", Some("uv"), &[]);
        write("legacy-tool", "1.0", None, &[]);

        let mut map = HashMap::new();
        for d in scan_site_packages_dir(&dir) {
            map.insert(d.norm_name.clone(), d);
        }
        let names: Vec<_> = compute_top_level(&map)
            .into_iter()
            .map(|d| d.norm_name)
            .collect();
        assert_eq!(names, vec!["httpx", "legacy-tool", "pandas"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn handles_multiline_license_header_with_whitespace_continuation() {
        let pandas = parse_metadata(
            "Metadata-Version: 2.1\nName: pandas\nVersion: 3.0.1\nLicense: BSD\n         \n         Copyright\nRequires-Dist: numpy>=1.26.0; python_version < \"3.14\"\nRequires-Dist: python-dateutil>=2.8.2\n\nBody",
        )
        .unwrap();
        assert_eq!(pandas.requires, vec!["numpy", "python-dateutil"]);
    }
}
