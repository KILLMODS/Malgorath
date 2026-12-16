use malgorath_stdlib::error::{ErrorKind, MlgError, MlgResult, Span};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const DEFAULT_ENTRY: &str = "src/main.mlg";
pub const DEFAULT_LANG_VERSION: &str = "3.4";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum DepSpec {
    Simple(String),
    Detailed {
        #[serde(default)]
        version: Option<String>,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        git: Option<String>,
        #[serde(default)]
        rev: Option<String>,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        registry: Option<String>,
    },
}

impl DepSpec {
    pub fn version_req(&self) -> String {
        match self {
            DepSpec::Simple(v) => v.clone(),
            DepSpec::Detailed { version, .. } => {
                version.clone().unwrap_or_else(|| "*".to_string())
            }
        }
    }

    pub fn path(&self) -> Option<&str> {
        match self {
            DepSpec::Simple(_) => None,
            DepSpec::Detailed { path, .. } => path.as_deref(),
        }
    }

    pub fn git(&self) -> Option<&str> {
        match self {
            DepSpec::Simple(_) => None,
            DepSpec::Detailed { git, .. } => git.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageMeta {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default = "default_license")]
    pub license: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default)]
    pub description: Option<String>,
}

fn default_license() -> String {
    "MIT".to_string()
}

fn default_entry() -> String {
    DEFAULT_ENTRY.to_string()
}

fn default_lang() -> String {
    DEFAULT_LANG_VERSION.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub package: PackageMeta,
    #[serde(default)]
    pub dependencies: BTreeMap<String, DepSpec>,
    #[serde(default, rename = "dev-dependencies")]
    pub dev_dependencies: BTreeMap<String, DepSpec>,
}

impl Manifest {
    pub fn load(project_root: &Path) -> MlgResult<Self> {
        let path = project_root.join("mlg.toml");
        let text = fs::read_to_string(&path).map_err(|e| {
            pkg_err(format!(
                "Не удалось прочитать манифест '{}': {}",
                path.display(),
                e
            ))
        })?;
        toml::from_str::<Manifest>(&text).map_err(|e| {
            pkg_err(format!(
                "Синтаксическая ошибка в '{}': {}",
                path.display(),
                e
            ))
        })
    }

    pub fn save(&self, project_root: &Path) -> MlgResult<()> {
        let path = project_root.join("mlg.toml");
        let text = toml::to_string_pretty(self)
            .map_err(|e| pkg_err(format!("Ошибка сериализации mlg.toml: {}", e)))?;
        fs::write(&path, text).map_err(|e| {
            pkg_err(format!(
                "Не удалось записать '{}': {}",
                path.display(),
                e
            ))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LockedPackage {
    pub name: String,
    pub version: String,
    pub source: String,
    pub sha256: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LockFile {
    pub format_version: u32,
    #[serde(default)]
    pub package: Vec<LockedPackage>,
}

impl LockFile {
    pub fn empty() -> Self {
        Self {
            format_version: 1,
            package: Vec::new(),
        }
    }

    pub fn load(project_root: &Path) -> MlgResult<Self> {
        let path = project_root.join("mlg.lock");
        if !path.exists() {
            return Ok(Self::empty());
        }
        let text = fs::read_to_string(&path).map_err(|e| {
            pkg_err(format!(
                "Не удалось прочитать lock-файл '{}': {}",
                path.display(),
                e
            ))
        })?;
        toml::from_str::<LockFile>(&text).map_err(|e| {
            pkg_err(format!(
                "Повреждён lock-файл '{}': {}",
                path.display(),
                e
            ))
        })
    }

    pub fn save(&self, project_root: &Path) -> MlgResult<()> {
        let path = project_root.join("mlg.lock");
        let header = "# Файл блокировки зависимостей Malgorath (создан автоматически, не редактируйте вручную)\n\n";
        let body = toml::to_string_pretty(self)
            .map_err(|e| pkg_err(format!("Ошибка сериализации mlg.lock: {}", e)))?;
        fs::write(&path, format!("{}{}", header, body)).map_err(|e| {
            pkg_err(format!(
                "Не удалось записать '{}': {}",
                path.display(),
                e
            ))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    pub fn parse(raw: &str) -> MlgResult<Self> {
        let cleaned = raw.trim().trim_start_matches('v');
        let core = cleaned.split(['-', '+']).next().unwrap_or(cleaned);
        let mut parts = core.split('.');
        let major = parts
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| pkg_err(format!("Некорректная версия semver '{}'.", raw)))?;
        let minor = parts
            .next()
            .map(|s| {
                s.parse::<u64>()
                    .map_err(|_| pkg_err(format!("Некорректная версия semver '{}'.", raw)))
            })
            .transpose()?
            .unwrap_or(0);
        let patch = parts
            .next()
            .map(|s| {
                s.parse::<u64>()
                    .map_err(|_| pkg_err(format!("Некорректная версия semver '{}'.", raw)))
            })
            .transpose()?
            .unwrap_or(0);
        if parts.next().is_some() {
            return Err(pkg_err(format!(
                "Слишком много компонентов в версии '{}'.",
                raw
            )));
        }
        Ok(Self {
            major,
            minor,
            patch,
        })
    }

    pub fn matches_req(&self, req: &str) -> MlgResult<bool> {
        let trimmed = req.trim();
        if trimmed.is_empty() || trimmed == "*" {
            return Ok(true);
        }
        for clause in trimmed.split(',').map(|c| c.trim()).filter(|c| !c.is_empty()) {
            let ok = if let Some(rest) = clause.strip_prefix(">=") {
                *self >= SemVer::parse(rest)?
            } else if let Some(rest) = clause.strip_prefix("<=") {
                *self <= SemVer::parse(rest)?
            } else if let Some(rest) = clause.strip_prefix('>') {
                *self > SemVer::parse(rest)?
            } else if let Some(rest) = clause.strip_prefix('<') {
                *self < SemVer::parse(rest)?
            } else if let Some(rest) = clause.strip_prefix('=') {
                *self == SemVer::parse(rest)?
            } else if let Some(rest) = clause.strip_prefix('~') {
                let min = SemVer::parse(rest)?;
                let max = SemVer {
                    major: min.major,
                    minor: min.minor.saturating_add(1),
                    patch: 0,
                };
                *self >= min && *self < max
            } else {
                let rest = clause.strip_prefix('^').unwrap_or(clause);
                let min = SemVer::parse(rest)?;
                let max = if min.major > 0 {
                    SemVer {
                        major: min.major.saturating_add(1),
                        minor: 0,
                        patch: 0,
                    }
                } else if min.minor > 0 {
                    SemVer {
                        major: 0,
                        minor: min.minor.saturating_add(1),
                        patch: 0,
                    }
                } else {
                    SemVer {
                        major: 0,
                        minor: 0,
                        patch: min.patch.saturating_add(1),
                    }
                };
                *self >= min && *self < max
            };
            if !ok {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

impl std::fmt::Display for SemVer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

pub fn pkg_err(message: impl Into<String>) -> MlgError {
    MlgError::new(ErrorKind::PackageError, "E032", Span::zero(), message)
}

pub fn malgorath_home() -> PathBuf {
    if let Ok(custom) = std::env::var("MALGORATH_HOME") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        if !home.trim().is_empty() {
            return PathBuf::from(home).join(".malgorath");
        }
    }
    PathBuf::from(".malgorath")
}

pub fn packages_cache_dir() -> PathBuf {
    malgorath_home().join("packages")
}

pub fn local_registry_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("MALGORATH_REGISTRY") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    malgorath_home().join("registry")
}

pub fn compute_dir_sha256(dir: &Path) -> MlgResult<String> {
    let mut files = Vec::new();
    collect_files_sorted(dir, dir, &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for rel in files {
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        hasher.update(rel_str.as_bytes());
        hasher.update([0u8]);
        let bytes = fs::read(dir.join(&rel)).map_err(|e| {
            pkg_err(format!(
                "Не удалось прочитать файл '{}' для расчёта SHA-256: {}",
                rel.display(),
                e
            ))
        })?;
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn collect_files_sorted(base: &Path, current: &Path, out: &mut Vec<PathBuf>) -> MlgResult<()> {
    let entries = fs::read_dir(current).map_err(|e| {
        pkg_err(format!(
            "Не удалось прочитать каталог '{}': {}",
            current.display(),
            e
        ))
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| pkg_err(format!("Ошибка обхода каталога: {}", e)))?;
        let path = entry.path();
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        if name_str == ".git" || name_str == "target" || name_str == ".mlg_cache" {
            continue;
        }
        if path.is_dir() {
            collect_files_sorted(base, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| pkg_err(format!("Ошибка относительного пути: {}", e)))?;
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> MlgResult<()> {
    fs::create_dir_all(dst).map_err(|e| {
        pkg_err(format!(
            "Не удалось создать каталог '{}': {}",
            dst.display(),
            e
        ))
    })?;
    let entries = fs::read_dir(src).map_err(|e| {
        pkg_err(format!(
            "Не удалось прочитать '{}': {}",
            src.display(),
            e
        ))
    })?;
    for entry in entries {
        let entry = entry.map_err(|e| pkg_err(format!("Ошибка обхода '{}': {}", src.display(), e)))?;
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" || name_str == "target" {
            continue;
        }
        let target = dst.join(&name);
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if path.is_file() {
            fs::copy(&path, &target).map_err(|e| {
                pkg_err(format!(
                    "Не удалось скопировать '{}' в '{}': {}",
                    path.display(),
                    target.display(),
                    e
                ))
            })?;
        }
    }
    Ok(())
}

pub fn validate_pkg_name(name: &str) -> MlgResult<()> {
    if name.is_empty()
        || name.contains("..")
        || name.contains('/')
        || name.contains('\\')
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(pkg_err(format!(
            "Недопустимое имя пакета '{}': разрешены только латиница, цифры, '_' и '-'.",
            name
        )));
    }
    Ok(())
}

pub fn init_project(dir: &Path, name: Option<&str>, is_lib: bool) -> MlgResult<PathBuf> {
    let pkg_name = match name {
        Some(n) => {
            validate_pkg_name(n)?;
            n.to_string()
        }
        None => {
            let fallback = dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("malgorath_app");
            let clean: String = fallback
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            if clean.is_empty() {
                "malgorath_app".to_string()
            } else {
                clean
            }
        }
    };

    fs::create_dir_all(dir.join("src")).map_err(|e| {
        pkg_err(format!(
            "Не удалось создать каталог проекта '{}': {}",
            dir.display(),
            e
        ))
    })?;
    fs::create_dir_all(dir.join("tests")).map_err(|e| {
        pkg_err(format!(
            "Не удалось создать каталог tests '{}': {}",
            dir.display(),
            e
        ))
    })?;

    let entry_path = if is_lib {
        "src/lib.mlg".to_string()
    } else {
        DEFAULT_ENTRY.to_string()
    };

    let manifest = Manifest {
        package: PackageMeta {
            name: pkg_name.clone(),
            version: "0.1.0".to_string(),
            author: Some(
                std::env::var("USER")
                    .or_else(|_| std::env::var("USERNAME"))
                    .unwrap_or_else(|_| "Malgorath Developer".to_string()),
            ),
            authors: Vec::new(),
            license: "MIT".to_string(),
            entry: entry_path.clone(),
            lang: DEFAULT_LANG_VERSION.to_string(),
            description: Some(format!("Пакет Malgorath '{}'", pkg_name)),
        },
        dependencies: BTreeMap::new(),
        dev_dependencies: BTreeMap::new(),
    };
    manifest.save(dir)?;

    let full_entry = dir.join(&entry_path);
    if !full_entry.exists() {
        let template = if is_lib {
            format!(
                "#[lang(3.4)]\n// Библиотечный пакет {name}\nopen seal [purity: pure, depth: 8] greet(in who: string): string {{\n    return \"Привет из пакета {name}, {{who}}!\";\n}} ::end[greet];\n",
                name = pkg_name
            )
        } else {
            format!(
                "#[lang(3.4)]\nforge::entry [\"{name}\"];\nvault<Time@1.0>::bind;\n#[clearance(user)]\n#[budget(10000)]\n\nseal [purity: io, depth: 8] main(): int {{\n    <imm> who: string := \"Malgorath 3.4\";\n    println(\"Привет, {{who}}!\");\n    return 0;\n}} ::end[main];\n",
                name = pkg_name
            )
        };
        fs::write(&full_entry, template).map_err(|e| {
            pkg_err(format!(
                "Не удалось создать файл точки входа '{}': {}",
                full_entry.display(),
                e
            ))
        })?;
    }

    let test_file = dir.join("tests").join("basic_test.mlg");
    if !test_file.exists() {
        let test_src = "#[lang(3.4)]\nforge::entry [\"basic_test\"];\nvault<Test@1.0>::bind;\n#[clearance(user)]\n#[budget(5000)]\n\nseal [purity: io, depth: 4] main(): int {\n    Test.assert_eq(2 + 2, 4, \"Базовая арифметика\");\n    return 0;\n} ::end[main];\n";
        let _ = fs::write(&test_file, test_src);
    }

    Ok(dir.join("mlg.toml"))
}

pub fn create_new_project(parent: &Path, name: &str, is_lib: bool) -> MlgResult<PathBuf> {
    validate_pkg_name(name)?;
    let target = parent.join(name);
    if target.exists() && target.join("mlg.toml").exists() {
        return Err(pkg_err(format!(
            "Проект '{}' уже существует в '{}'.",
            name,
            target.display()
        )));
    }
    init_project(&target, Some(name), is_lib)?;
    Ok(target)
}

#[derive(Debug, Clone)]
pub struct ResolvedDep {
    pub name: String,
    pub version: String,
    pub root_dir: PathBuf,
    pub entry_file: PathBuf,
    pub source: String,
    pub sha256: String,
    pub dependencies: Vec<String>,
}

fn find_best_registry_version(name: &str, req: &str) -> MlgResult<Option<(SemVer, PathBuf)>> {
    let reg_pkg_dir = local_registry_dir().join(name);
    if !reg_pkg_dir.exists() {
        return Ok(None);
    }
    let mut candidates = Vec::new();
    let entries = fs::read_dir(&reg_pkg_dir).map_err(|e| {
        pkg_err(format!(
            "Ошибка чтения реестра '{}': {}",
            reg_pkg_dir.display(),
            e
        ))
    })?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("mlg.toml").exists() {
            if let Ok(m) = Manifest::load(&p) {
                if let Ok(v) = SemVer::parse(&m.package.version) {
                    if v.matches_req(req)? {
                        candidates.push((v, p));
                    }
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(candidates.into_iter().next())
}

fn find_cached_version(name: &str, req: &str) -> MlgResult<Option<(SemVer, PathBuf)>> {
    let cache_root = packages_cache_dir().join(name);
    if !cache_root.exists() {
        return Ok(None);
    }
    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir(&cache_root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && p.join("mlg.toml").exists() {
                if let Ok(m) = Manifest::load(&p) {
                    if let Ok(v) = SemVer::parse(&m.package.version) {
                        if v.matches_req(req)? {
                            candidates.push((v, p));
                        }
                    }
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(candidates.into_iter().next())
}

fn materialize_package(
    project_root: &Path,
    name: &str,
    spec: &DepSpec,
    offline: bool,
) -> MlgResult<ResolvedDep> {
    validate_pkg_name(name)?;
    let req = spec.version_req();

    // 1. Локальный путь
    if let Some(rel_path) = spec.path() {
        let resolved = if Path::new(rel_path).is_absolute() {
            PathBuf::from(rel_path)
        } else {
            project_root.join(rel_path)
        };
        if !resolved.exists() {
            return Err(pkg_err(format!(
                "Локальная зависимость '{}' не найдена по пути '{}'.",
                name,
                resolved.display()
            )));
        }
        let manifest = Manifest::load(&resolved)?;
        let ver = SemVer::parse(&manifest.package.version)?;
        if !ver.matches_req(&req)? {
            return Err(pkg_err(format!(
                "Версия локального пакета '{}' ({}) не удовлетворяет требованию '{}'.",
                name, ver, req
            )));
        }
        let sha256 = compute_dir_sha256(&resolved)?;
        let cache_dir = packages_cache_dir().join(name).join(ver.to_string());
        copy_dir_recursive(&resolved, &cache_dir)?;
        return Ok(ResolvedDep {
            name: name.to_string(),
            version: ver.to_string(),
            entry_file: resolved.join(&manifest.package.entry),
            root_dir: resolved,
            source: format!("path+{}", rel_path),
            sha256,
            dependencies: manifest.dependencies.keys().cloned().collect(),
        });
    }

    // 2. Git-репозиторий
    if let Some(git_url) = spec.git() {
        let tag = match spec {
            DepSpec::Detailed { rev: Some(r), .. } => r.clone(),
            DepSpec::Detailed {
                branch: Some(b), ..
            } => b.clone(),
            _ => "HEAD".to_string(),
        };
        let cache_dir = packages_cache_dir()
            .join(name)
            .join(format!("git_{}", sanitize_tag(&tag)));
        if !cache_dir.exists() {
            if offline {
                return Err(pkg_err(format!(
                    "Офлайн-режим: git-зависимость '{}' ({}) отсутствует в кэше '{}'.",
                    name,
                    git_url,
                    cache_dir.display()
                )));
            }
            fs::create_dir_all(cache_dir.parent().unwrap_or_else(|| Path::new(".")))
                .map_err(|e| pkg_err(format!("Ошибка создания кэша: {}", e)))?;
            let status = Command::new("git")
                .arg("clone")
                .arg("--depth")
                .arg("1")
                .arg(git_url)
                .arg(&cache_dir)
                .output()
                .map_err(|e| pkg_err(format!("Не удалось запустить git для '{}': {}", git_url, e)))?;
            if !status.status.success() {
                return Err(pkg_err(format!(
                    "git clone '{}' завершился ошибкой: {}",
                    git_url,
                    String::from_utf8_lossy(&status.stderr).trim()
                )));
            }
            if tag != "HEAD" {
                let co = Command::new("git")
                    .arg("-C")
                    .arg(&cache_dir)
                    .arg("checkout")
                    .arg(&tag)
                    .output()
                    .map_err(|e| pkg_err(format!("Ошибка git checkout '{}': {}", tag, e)))?;
                if !co.status.success() {
                    return Err(pkg_err(format!(
                        "git checkout '{}' завершился ошибкой: {}",
                        tag,
                        String::from_utf8_lossy(&co.stderr).trim()
                    )));
                }
            }
        }
        let manifest = Manifest::load(&cache_dir)?;
        let ver = SemVer::parse(&manifest.package.version)?;
        let sha256 = compute_dir_sha256(&cache_dir)?;
        return Ok(ResolvedDep {
            name: name.to_string(),
            version: ver.to_string(),
            entry_file: cache_dir.join(&manifest.package.entry),
            root_dir: cache_dir,
            source: format!("git+{}#{}", git_url, tag),
            sha256,
            dependencies: manifest.dependencies.keys().cloned().collect(),
        });
    }

    // 3. Локальный реестр ~/.malgorath/registry -> Кэш ~/.malgorath/packages
    if let Some((ver, reg_dir)) = find_best_registry_version(name, &req)? {
        let sha256 = compute_dir_sha256(&reg_dir)?;
        let cache_dir = packages_cache_dir().join(name).join(ver.to_string());
        if !cache_dir.exists() {
            copy_dir_recursive(&reg_dir, &cache_dir)?;
        }
        let manifest = Manifest::load(&cache_dir)?;
        return Ok(ResolvedDep {
            name: name.to_string(),
            version: ver.to_string(),
            entry_file: cache_dir.join(&manifest.package.entry),
            root_dir: cache_dir,
            source: format!("registry+local:{}@{}", name, ver),
            sha256,
            dependencies: manifest.dependencies.keys().cloned().collect(),
        });
    }

    if let Some((ver, cache_dir)) = find_cached_version(name, &req)? {
        let manifest = Manifest::load(&cache_dir)?;
        let sha256 = compute_dir_sha256(&cache_dir)?;
        return Ok(ResolvedDep {
            name: name.to_string(),
            version: ver.to_string(),
            entry_file: cache_dir.join(&manifest.package.entry),
            root_dir: cache_dir,
            source: format!("cache:{}@{}", name, ver),
            sha256,
            dependencies: manifest.dependencies.keys().cloned().collect(),
        });
    }

    Err(pkg_err(format!(
        "Пакет '{}' (требование '{}') не найден в реестре '{}' и кэше '{}'.{}",
        name,
        req,
        local_registry_dir().display(),
        packages_cache_dir().display(),
        if offline { " (включён офлайн-режим)" } else { "" }
    )))
}

fn sanitize_tag(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn resolve_all(
    project_root: &Path,
    offline: bool,
    verify_lock_hashes: bool,
) -> MlgResult<(Manifest, LockFile, BTreeMap<String, ResolvedDep>)> {
    let manifest = Manifest::load(project_root)?;
    let existing_lock = LockFile::load(project_root)?;
    let locked_by_name: BTreeMap<String, LockedPackage> = existing_lock
        .package
        .iter()
        .cloned()
        .map(|p| (p.name.clone(), p))
        .collect();

    let mut reqs_by_pkg: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut resolved_map: BTreeMap<String, ResolvedDep> = BTreeMap::new();
    let mut queue: VecDeque<(PathBuf, String, DepSpec)> = VecDeque::new();

    for (name, spec) in manifest
        .dependencies
        .iter()
        .chain(manifest.dev_dependencies.iter())
    {
        queue.push_back((project_root.to_path_buf(), name.clone(), spec.clone()));
    }

    let mut visited = BTreeSet::new();
    while let Some((base_dir, name, spec)) = queue.pop_front() {
        let req = spec.version_req();
        reqs_by_pkg.entry(name.clone()).or_default().push(req.clone());

        if let Some(already) = resolved_map.get(&name) {
            let v = SemVer::parse(&already.version)?;
            if !v.matches_req(&req)? {
                return Err(pkg_err(format!(
                    "Конфликт версий пакета '{}': выбрана {}, но требуется '{}' (все требования: {}).",
                    name,
                    already.version,
                    req,
                    reqs_by_pkg
                        .get(&name)
                        .map(|list| list.join(", "))
                        .unwrap_or_default()
                )));
            }
            continue;
        }

        let dep = materialize_package(&base_dir, &name, &spec, offline)?;
        let dep_ver = SemVer::parse(&dep.version)?;
        if let Some(all_reqs) = reqs_by_pkg.get(&name) {
            for r in all_reqs {
                if !dep_ver.matches_req(r)? {
                    return Err(pkg_err(format!(
                        "Конфликт версий для '{}': {} не удовлетворяет '{}'.",
                        name, dep_ver, r
                    )));
                }
            }
        }

        if verify_lock_hashes {
            if let Some(locked) = locked_by_name.get(&name) {
                if locked.version == dep.version && locked.sha256 != dep.sha256 {
                    return Err(pkg_err(format!(
                        "Нарушение целостности пакета '{}@{}': ожидался SHA-256 {}, получен {}.",
                        name, dep.version, locked.sha256, dep.sha256
                    )));
                }
            }
        }

        if visited.insert(name.clone()) {
            let dep_manifest = Manifest::load(&dep.root_dir)?;
            for (sub_name, sub_spec) in dep_manifest.dependencies {
                queue.push_back((dep.root_dir.clone(), sub_name, sub_spec));
            }
        }
        resolved_map.insert(name, dep);
    }

    let mut new_lock = LockFile::empty();
    for dep in resolved_map.values() {
        new_lock.package.push(LockedPackage {
            name: dep.name.clone(),
            version: dep.version.clone(),
            source: dep.source.clone(),
            sha256: dep.sha256.clone(),
            dependencies: dep.dependencies.clone(),
        });
    }

    Ok((manifest, new_lock, resolved_map))
}

pub fn install_packages(project_root: &Path, offline: bool) -> MlgResult<LockFile> {
    let (_manifest, lock, _resolved) = resolve_all(project_root, offline, true)?;
    lock.save(project_root)?;
    Ok(lock)
}

pub fn update_packages(project_root: &Path, offline: bool) -> MlgResult<LockFile> {
    let (_manifest, lock, _resolved) = resolve_all(project_root, offline, false)?;
    lock.save(project_root)?;
    Ok(lock)
}

pub fn add_dependency(
    project_root: &Path,
    name: &str,
    version: Option<&str>,
    path: Option<&str>,
    git: Option<&str>,
    dev: bool,
    offline: bool,
) -> MlgResult<LockFile> {
    validate_pkg_name(name)?;
    let mut manifest = Manifest::load(project_root)?;
    let spec = if path.is_none() && git.is_none() {
        DepSpec::Simple(version.unwrap_or("^1.0").to_string())
    } else {
        DepSpec::Detailed {
            version: version.map(|s| s.to_string()),
            path: path.map(|s| s.to_string()),
            git: git.map(|s| s.to_string()),
            rev: None,
            branch: None,
            registry: None,
        }
    };
    if dev {
        manifest.dev_dependencies.insert(name.to_string(), spec);
    } else {
        manifest.dependencies.insert(name.to_string(), spec);
    }
    manifest.save(project_root)?;
    install_packages(project_root, offline)
}

pub fn remove_dependency(project_root: &Path, name: &str) -> MlgResult<bool> {
    let mut manifest = Manifest::load(project_root)?;
    let removed_main = manifest.dependencies.remove(name).is_some();
    let removed_dev = manifest.dev_dependencies.remove(name).is_some();
    if !removed_main && !removed_dev {
        return Err(pkg_err(format!(
            "Зависимость '{}' не найдена в mlg.toml.",
            name
        )));
    }
    manifest.save(project_root)?;
    let _ = install_packages(project_root, true);
    Ok(true)
}

pub fn publish_package(project_root: &Path, registry_dir: Option<&Path>) -> MlgResult<(String, PathBuf)> {
    let manifest = Manifest::load(project_root)?;
    validate_pkg_name(&manifest.package.name)?;
    let _ = SemVer::parse(&manifest.package.version)?;
    let entry_path = project_root.join(&manifest.package.entry);
    if !entry_path.exists() {
        return Err(pkg_err(format!(
            "Невозможно опубликовать '{}': точка входа '{}' не найдена.",
            manifest.package.name,
            entry_path.display()
        )));
    }
    let reg = registry_dir
        .map(PathBuf::from)
        .unwrap_or_else(local_registry_dir);
    let dest = reg
        .join(&manifest.package.name)
        .join(&manifest.package.version);
    copy_dir_recursive(project_root, &dest)?;
    let sha = compute_dir_sha256(&dest)?;
    let sha_file = dest.join(".sha256");
    fs::write(&sha_file, format!("{}\n", sha))
        .map_err(|e| pkg_err(format!("Ошибка записи контрольной суммы '{}': {}", sha_file.display(), e)))?;
    Ok((sha, dest))
}

pub fn search_registry(query: &str, registry_dir: Option<&Path>) -> MlgResult<Vec<(String, String, String)>> {
    let reg = registry_dir
        .map(PathBuf::from)
        .unwrap_or_else(local_registry_dir);
    if !reg.exists() {
        return Ok(Vec::new());
    }
    let q = query.trim().to_ascii_lowercase();
    let mut found = Vec::new();
    let entries = fs::read_dir(&reg)
        .map_err(|e| pkg_err(format!("Ошибка чтения реестра '{}': {}", reg.display(), e)))?;
    for pkg_entry in entries.flatten() {
        let pkg_path = pkg_entry.path();
        if !pkg_path.is_dir() {
            continue;
        }
        let pkg_name = pkg_entry.file_name().to_string_lossy().to_string();
        if let Ok(vers) = fs::read_dir(&pkg_path) {
            for ver_entry in vers.flatten() {
                let vp = ver_entry.path();
                if vp.join("mlg.toml").exists() {
                    if let Ok(m) = Manifest::load(&vp) {
                        let desc = m.package.description.clone().unwrap_or_default();
                        if q.is_empty()
                            || pkg_name.to_ascii_lowercase().contains(&q)
                            || desc.to_ascii_lowercase().contains(&q)
                        {
                            found.push((m.package.name, m.package.version, desc));
                        }
                    }
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

pub fn format_dependency_tree(project_root: &Path, offline: bool) -> MlgResult<String> {
    let (manifest, _lock, resolved) = resolve_all(project_root, offline, true)?;
    let mut out = format!("{} v{}\n", manifest.package.name, manifest.package.version);
    let root_deps: Vec<String> = manifest.dependencies.keys().cloned().collect();
    for (idx, dep_name) in root_deps.iter().enumerate() {
        let is_last = idx + 1 == root_deps.len();
        render_tree_node(dep_name, "", is_last, &resolved, &mut out);
    }
    Ok(out)
}

fn render_tree_node(
    name: &str,
    prefix: &str,
    is_last: bool,
    resolved: &BTreeMap<String, ResolvedDep>,
    out: &mut String,
) {
    let branch = if is_last { "└── " } else { "├── " };
    if let Some(dep) = resolved.get(name) {
        out.push_str(&format!(
            "{}{}{} v{} ({})\n",
            prefix, branch, dep.name, dep.version, dep.source
        ));
        let child_prefix = format!("{}{}", prefix, if is_last { "    " } else { "│   " });
        for (idx, sub) in dep.dependencies.iter().enumerate() {
            let sub_last = idx + 1 == dep.dependencies.len();
            render_tree_node(sub, &child_prefix, sub_last, resolved, out);
        }
    } else {
        out.push_str(&format!("{}{}{} (?)\n", prefix, branch, name));
    }
}

pub fn clean_cache_and_build(project_root: &Path, clean_global_cache: bool) -> MlgResult<usize> {
    let mut removed = 0usize;
    for dir_name in [".mlg_cache", "target", "dist"] {
        let p = project_root.join(dir_name);
        if p.exists() {
            fs::remove_dir_all(&p)
                .map_err(|e| pkg_err(format!("Ошибка очистки '{}': {}", p.display(), e)))?;
            removed += 1;
        }
    }
    if clean_global_cache {
        let cache = packages_cache_dir();
        if cache.exists() {
            fs::remove_dir_all(&cache)
                .map_err(|e| pkg_err(format!("Ошибка очистки кэша '{}': {}", cache.display(), e)))?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Находит точку входа пакета для директивы `include pkg "name";`.
pub fn resolve_package_entry(project_root: &Path, pkg_name: &str) -> MlgResult<PathBuf> {
    validate_pkg_name(pkg_name)?;
    if project_root.join("mlg.toml").exists() {
        let manifest = Manifest::load(project_root)?;
        if let Some(spec) = manifest
            .dependencies
            .get(pkg_name)
            .or_else(|| manifest.dev_dependencies.get(pkg_name))
        {
            let dep = materialize_package(project_root, pkg_name, spec, true)?;
            if dep.entry_file.exists() {
                return Ok(dep.entry_file);
            }
        }
    }

    // Fallback: локальный пакет в ./packages/<name>, кэше или реестре
    let local_pkg = project_root.join("packages").join(pkg_name);
    if local_pkg.join("mlg.toml").exists() {
        let m = Manifest::load(&local_pkg)?;
        let entry = local_pkg.join(&m.package.entry);
        if entry.exists() {
            return Ok(entry);
        }
    }

    if let Some((_v, dir)) = find_cached_version(pkg_name, "*")? {
        let m = Manifest::load(&dir)?;
        let entry = dir.join(&m.package.entry);
        if entry.exists() {
            return Ok(entry);
        }
    }

    if let Some((_v, dir)) = find_best_registry_version(pkg_name, "*")? {
        let m = Manifest::load(&dir)?;
        let entry = dir.join(&m.package.entry);
        if entry.exists() {
            return Ok(entry);
        }
    }

    Err(pkg_err(format!(
        "Пакет '{}' не найден. Добавьте его в mlg.toml или выполните 'malgo-raf pkg install'.",
        pkg_name
    )))
}
