use std::fs;
use std::path::{Path, PathBuf};

use zed_extension_api::{
    self as zed, Architecture, LanguageServerId, LanguageServerInstallationStatus, Os, Result,
    settings::LspSettings,
};

pub struct Package {
    pub name: String,
    pub executable: &'static str,
}

pub fn package(os: Os, arch: Architecture) -> Result<Package> {
    let platform = match os {
        Os::Mac => "darwin",
        Os::Linux => "linux",
        Os::Windows => "win32",
    };
    let cpu = match arch {
        Architecture::Aarch64 => "arm64",
        Architecture::X8664 => "x64",
        Architecture::X86 => {
            return Err("sqlty publishes no executable for 32-bit x86: install sqlty and set lsp.sqlty.binary.path".into());
        }
    };
    let executable = match os {
        Os::Windows => "sqlty.exe",
        Os::Mac | Os::Linux => "sqlty",
    };
    Ok(Package {
        name: format!("@sqlty/cli-{platform}-{cpu}"),
        executable,
    })
}

pub fn executable(work_dir: &Path, package: &Package) -> PathBuf {
    work_dir
        .join("node_modules")
        .join(&package.name)
        .join("bin")
        .join(package.executable)
}

pub fn to_install(latest: Result<String>, installed: Option<String>) -> Result<Option<String>> {
    match (latest, installed) {
        (Ok(latest), Some(installed)) if latest == installed => Ok(None),
        (Ok(latest), _) => Ok(Some(latest)),
        (Err(_), Some(_)) => Ok(None),
        (Err(error), None) => Err(error),
    }
}

pub fn kept(installed: Result<()>, previous: Option<String>) -> Result<()> {
    match (installed, previous) {
        (Err(error), None) => Err(error),
        _ => Ok(()),
    }
}

pub fn configured(root: &str, path: &str) -> String {
    Path::new(root).join(path).to_string_lossy().into_owned()
}

pub fn found(
    root: &str,
    path: Option<String>,
    on_path: impl FnOnce() -> Option<String>,
) -> Option<String> {
    path.map(|path| configured(root, &path)).or_else(on_path)
}

fn install(id: &LanguageServerId) -> Result<String> {
    let (os, arch) = zed::current_platform();
    let package = package(os, arch)?;
    let installed = zed::npm_package_installed_version(&package.name)?;
    let latest = zed::npm_package_latest_version(&package.name);
    if let Some(version) = to_install(latest, installed.clone())? {
        zed::set_language_server_installation_status(
            id,
            &LanguageServerInstallationStatus::Downloading,
        );
        let result = zed::npm_install_package(&package.name, &version);
        zed::set_language_server_installation_status(id, &LanguageServerInstallationStatus::None);
        kept(result, installed)?;
    }
    let work_dir = std::env::current_dir().map_err(|error| error.to_string())?;
    Ok(executable(&work_dir, &package)
        .to_string_lossy()
        .into_owned())
}

struct Sqlty {
    installed: Option<String>,
}

impl Sqlty {
    fn installed(&mut self, id: &LanguageServerId) -> Result<String> {
        if let Some(path) = self
            .installed
            .as_ref()
            .filter(|path| fs::metadata(path).is_ok_and(|stat| stat.is_file()))
        {
            return Ok(path.clone());
        }
        let path = install(id)?;
        self.installed = Some(path.clone());
        Ok(path)
    }
}

impl zed::Extension for Sqlty {
    fn new() -> Self {
        Sqlty { installed: None }
    }

    fn language_server_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let (path, arguments, env) = LspSettings::for_worktree(id.as_ref(), worktree)
            .ok()
            .and_then(|settings| settings.binary)
            .map_or((None, None, None), |binary| {
                (binary.path, binary.arguments, binary.env)
            });
        let command = found(&worktree.root_path(), path, || worktree.which("sqlty"))
            .map_or_else(|| self.installed(id), Ok)?;
        Ok(zed::Command {
            command,
            args: arguments.unwrap_or_else(|| vec!["server".into()]),
            env: env.map(Vec::from_iter).unwrap_or_default(),
        })
    }
}

zed::register_extension!(Sqlty);
