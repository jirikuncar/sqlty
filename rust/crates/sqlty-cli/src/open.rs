use std::path::{Component, Path, PathBuf};

use sqlty_project::{Flags, Options, Shared, Workspace};
use sqlty_python::project::{normalized, Discovery};

use crate::args::Common;
use crate::host::{warn_all, Host};

pub(crate) fn pure(path: &Path) -> PathBuf {
    let pure: PathBuf = path
        .components()
        .filter(|component| *component != Component::CurDir)
        .collect();
    match pure.as_os_str().is_empty() {
        true => PathBuf::from("."),
        false => pure,
    }
}

pub(crate) fn enter_project(host: &mut dyn Host, project: Option<&Path>) -> Result<(), String> {
    let Some(project) = project else {
        return Ok(());
    };
    if !host.cwd().join(project).is_dir() {
        return Err(format!("--project {}: not a directory", project.display()));
    }
    host.find_environment_from(project);
    Ok(())
}

pub(crate) fn open_workspace(
    host: &mut dyn Host,
    common: &Common,
    severities: Vec<(String, String)>,
    untyped: Option<String>,
    parse: bool,
) -> Result<Workspace, String> {
    enter_project(host, common.project.as_deref())?;
    let files = Shared(host.files());
    let cwd = host.cwd();
    let config_file = match &common.config_file {
        Some(file) => Some(file.clone()),
        None if !common.isolated => host
            .env("SQLTY_CONFIG_FILE")
            .filter(|env| !env.is_empty())
            .map(PathBuf::from),
        None => None,
    };
    let mut flags = Flags::new(
        &cwd,
        config_file.as_deref(),
        common.isolated,
        &common.config,
        severities,
        &files,
    )?;
    let inline = flags.take_discovery();
    if !common.schema.is_empty() {
        let entries = common
            .schema
            .iter()
            .cloned()
            .map(toml::Value::String)
            .collect();
        flags.schema = Some(toml::Value::Array(entries));
    }
    flags.dialect.clone_from(&common.dialect);
    flags.untyped = untyped;
    flags.python_version = common
        .python_version
        .as_deref()
        .and_then(sqlty_python::config::python_version);
    let strings = |value: Option<&toml::Value>| -> Option<Vec<String>> {
        let items = value?.as_array()?.iter();
        Some(
            items
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect(),
        )
    };
    let mut discovery = Discovery::new(Box::new(files.clone()), &cwd);
    if common.isolated {
        discovery = discovery.isolated();
    }
    if let Some(fixed) = flags.fixed_discovery() {
        discovery = discovery.fixed(fixed);
    }
    if let Some(exclude) = common
        .exclude
        .clone()
        .or_else(|| strings(inline.get("exclude")))
    {
        discovery = discovery.exclude(&exclude);
    }
    let mut extend = strings(inline.get("extend-exclude")).unwrap_or_default();
    extend.extend(common.extend_exclude.iter().cloned());
    discovery = discovery.extend_exclude(&extend);
    let respect = match (common.respect_gitignore, common.no_respect_gitignore) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => inline
            .get("respect-gitignore")
            .and_then(toml::Value::as_bool),
    };
    if let Some(respect) = respect {
        discovery = discovery.respect_gitignore(respect);
    }
    let mut paths: Vec<PathBuf> = common.paths.iter().map(|path| pure(path)).collect();
    if paths.is_empty() {
        paths.push(common.project.as_deref().map_or(PathBuf::from("."), pure));
    }
    match &common.python {
        Some(python) => host.use_environment(python, "--python")?,
        None => {
            let mut chosen = None;
            for path in &paths {
                let found = flags.python(&normalized(&cwd.join(path)), &discovery)?;
                match (&chosen, found) {
                    (None, found) => chosen = Some(found),
                    (Some(known), found) if *known == found => {}
                    _ => {
                        return Err("the paths name different Python environments \
                                    (python); check them separately or pass --python"
                            .to_string())
                    }
                }
            }
            if let Some(python) = chosen.flatten() {
                let chosen_by = match flags.overrides.contains_key("python") {
                    true => "--config",
                    false => "python",
                };
                host.use_environment(&python, chosen_by)?;
            }
        }
    }
    let options = Options {
        version: flags.python_version.unwrap_or(host.python()),
        flags,
        discovery,
        extra_roots: host.extra_roots(),
        force_exclude: common.force_exclude,
        parse,
    };
    let workspace = Workspace::open(&paths, files, options);
    if let Ok(workspace) = &workspace {
        warn_all(host, workspace);
    }
    workspace
}
