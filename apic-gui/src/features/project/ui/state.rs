//! State owned by the project feature: where the active project lives, the
//! in-flight file dialog, and why the last picked folder was refused.

use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use eframe::egui;

use crate::features::project::data::{self, ImportSource, NewKind, PickKind};
use crate::features::project::domain::open_refusal;

/// Everything the project feature owns. `App` holds one of these; no other
/// feature may read or write it.
#[derive(Default)]
pub(crate) struct ProjectState {
    /// Absolute root of the active project (the dir containing `.apic/`). `None`
    /// when no project is open. All discovery resolves against this, never cwd.
    pub(crate) project_root: Option<PathBuf>,

    /// The contracts working dir consumed by import / new-request / delete,
    /// kept in sync with the active project by [`ProjectState::locate`].
    pub(crate) root: Option<PathBuf>,

    /// The `.apic` directory, for locating templates.
    pub(crate) apic_dir: Option<PathBuf>,

    /// In-flight native file dialog, run on a background thread so the portal
    /// call never blocks the UI, plus the action to perform on its result.
    pub(crate) pending: Option<(PickKind, Receiver<Option<PathBuf>>)>,

    /// Why the folder picked with Open was refused, shown in a popup until
    /// dismissed. `None` when there is nothing to show.
    pub(crate) refusal: Option<String>,

    /// The file picked for an import into a new project and its format,
    /// held until its folder is picked.
    pub(crate) import_src: Option<(PathBuf, ImportSource)>,

    /// The environment an export fills variable values from, held while its
    /// save dialog is open.
    pub(crate) export_env: Option<String>,
}

/// A one-shot action from the project menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProjectAction {
    /// `[ Open ]`: launch the folder picker.
    Open,
    /// `[ New ]`: launch the folder picker.
    New,
    /// `[ Import ]` → Postman collection or OpenAPI spec: launch the file
    /// picker.
    Import(ImportSource),
    /// `[ Export ]` → Postman collection or OpenAPI spec: launch the save
    /// dialog. The app shell starts it through
    /// [`ProjectState::start_export`], which takes the selected environment.
    Export(ImportSource),
    /// "+ New request" or "+ New template" with no project open: launch the
    /// folder picker for the project to create it in.
    PickForNew(NewKind),
    /// Close the refused-folder popup.
    DismissRefusal,
}

/// Something a project action asks the app shell to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProjectEvent {
    /// This folder is now the active project: reload it and remember it.
    Opened(PathBuf),
    /// Contracts were written into the project, so reload it.
    ContractsChanged,
    /// Text for the shell status line.
    Status(String),
    /// The picked folder is now the project: open the new request or new
    /// template dialog. Always follows `Opened`.
    OpenNewDialog(NewKind),
}

impl ProjectState {
    /// Applies one action from the project menu.
    ///
    /// # Arguments
    ///
    /// * `action` - what the view asked for
    /// * `ctx` - repainted once a picker returns
    ///
    /// # Returns
    ///
    /// What the app shell must apply, in order.
    pub(crate) fn handle(
        &mut self,
        action: ProjectAction,
        ctx: &egui::Context,
    ) -> Vec<ProjectEvent> {
        match action {
            ProjectAction::Open => self.start_pick(PickKind::OpenProject, ctx),
            ProjectAction::New => self.start_pick(PickKind::NewProject, ctx),
            ProjectAction::Import(source) => self.start_pick(PickKind::Import(source), ctx),
            ProjectAction::Export(source) => self.start_export(source, None, ctx),
            ProjectAction::PickForNew(kind) => self.start_pick(PickKind::NewTarget(kind), ctx),
            ProjectAction::DismissRefusal => {
                self.refusal = None;
                Vec::new()
            }
        }
    }

    /// Starts a picker unless one is already pending. A second dialog cannot
    /// start while one is pending.
    fn start_pick(&mut self, kind: PickKind, ctx: &egui::Context) -> Vec<ProjectEvent> {
        if self.pending.is_some() {
            return Vec::new();
        }
        let ctx = ctx.clone();
        let rx = data::pick(kind, move || ctx.request_repaint());
        self.pending = Some((kind, rx));
        vec![ProjectEvent::Status("Waiting for the file dialog…".into())]
    }

    /// Starts the save dialog for an export of the open project, unless a
    /// dialog is already pending.
    ///
    /// # Arguments
    ///
    /// * `source` - what to export
    /// * `env` - the selected environment, whose shared file fills variable
    ///   values
    /// * `ctx` - repainted once the dialog returns
    pub(crate) fn start_export(
        &mut self,
        source: ImportSource,
        env: Option<String>,
        ctx: &egui::Context,
    ) -> Vec<ProjectEvent> {
        if self.pending.is_some() {
            return Vec::new();
        }
        let Some(project_root) = self.project_root.clone() else {
            return vec![ProjectEvent::Status("no project to export".into())];
        };
        let name = project_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "apic".to_string());
        let file_name = match source {
            ImportSource::Postman => format!("{name}.postman.json"),
            ImportSource::OpenApi => format!("{name}.openapi.yaml"),
            ImportSource::Bruno => unreachable!("Bruno is import only"),
        };
        // Suggest the folder above the project, since a `.json` export
        // inside the contracts folder would be read as a contract.
        let dir = project_root.parent().map(PathBuf::from);
        self.export_env = env;
        let ctx = ctx.clone();
        let rx = data::pick_save(source, file_name, dir, move || ctx.request_repaint());
        self.pending = Some((PickKind::Export(source), rx));
        vec![ProjectEvent::Status("Waiting for the file dialog…".into())]
    }

    /// Writes the export chosen in the save dialog.
    pub(crate) fn finish_export(
        &mut self,
        out: PathBuf,
        source: ImportSource,
    ) -> Vec<ProjectEvent> {
        let env = self.export_env.take();
        let (Some(project_root), Some(root)) = (self.project_root.clone(), self.root.clone())
        else {
            return vec![ProjectEvent::Status("no project to export".into())];
        };
        let shown = apic_core::file::home_relative(&apic_core::file::to_slash(&out));
        let status = match data::export(source, &project_root, &root, &out, env.as_deref()) {
            Ok((n, 0)) => format!("exported {n} contract(s) to {shown}"),
            Ok((n, w)) => format!("exported {n} contract(s) to {shown}, {w} warning(s)"),
            Err(e) => format!("export error: {e}"),
        };
        // A `.json` export inside the contracts folder shows up as a
        // contract, so the tree reloads.
        vec![ProjectEvent::ContractsChanged, ProjectEvent::Status(status)]
    }

    /// Polls the in-flight dialog and runs its action once a path is chosen (or
    /// clears it on cancel). Called every frame from `App::ui`.
    pub(crate) fn poll(&mut self, ctx: &egui::Context) -> Vec<ProjectEvent> {
        let Some((kind, rx)) = &self.pending else {
            return Vec::new();
        };
        match rx.try_recv() {
            Ok(result) => {
                let kind = *kind;
                self.pending = None;
                let events = match (kind, result) {
                    (PickKind::OpenProject, Some(p)) => self.finish_open(p),
                    (PickKind::NewProject, Some(p)) => self.finish_new(p),
                    (PickKind::Import(source), Some(p)) if self.root.is_none() => {
                        self.import_src = Some((p, source));
                        return self.start_pick(PickKind::ImportTarget, ctx);
                    }
                    (PickKind::Import(source), Some(p)) => self.finish_import(p, source),
                    (PickKind::Export(source), Some(p)) => self.finish_export(p, source),
                    (PickKind::ImportTarget, Some(folder)) => match self.import_src.take() {
                        Some((src, source)) => self.finish_import_into_new(folder, src, source),
                        None => Vec::new(),
                    },
                    (PickKind::NewTarget(kind), Some(p)) => self.finish_new_for(p, kind),
                    (_, None) => self.cancel_pick(),
                };
                if events.is_empty() {
                    // Cancelled or refused: replace "Waiting for the file
                    // dialog…" with what the footer showed before it.
                    vec![ProjectEvent::Status(self.idle_status())]
                } else {
                    events
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint();
                Vec::new()
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pending = None;
                Vec::new()
            }
        }
    }

    /// Forgets a file held for an import into a new project, since a
    /// cancelled pick at either step abandons that import.
    ///
    /// # Returns
    ///
    /// No events, so the caller shows the idle status.
    pub(crate) fn cancel_pick(&mut self) -> Vec<ProjectEvent> {
        self.import_src = None;
        self.export_env = None;
        Vec::new()
    }

    /// The footer text when nothing is happening: the contracts folder of the
    /// open project, or the hint to open one.
    fn idle_status(&self) -> String {
        match &self.root {
            Some(root) => apic_core::file::home_relative(&apic_core::file::to_slash(root)),
            None => "No project open. Use Open or New.".to_string(),
        }
    }

    /// Opens a chosen folder when it is already a project, otherwise
    /// refuses it in a popup and leaves the open project as it is.
    pub(crate) fn finish_open(&mut self, folder: PathBuf) -> Vec<ProjectEvent> {
        let location = apic_core::file::home_relative(&apic_core::file::to_slash(&folder));
        match open_refusal(data::has_config(&folder), &location) {
            Some(refusal) => {
                self.refusal = Some(refusal);
                Vec::new()
            }
            None => self.activate(folder),
        }
    }

    /// Initialize a fresh project in `folder` (opening it if it already is one).
    fn finish_new(&mut self, folder: PathBuf) -> Vec<ProjectEvent> {
        match data::init(&folder) {
            Ok(()) | Err(_) => self.activate(folder), // Err = already a project
        }
    }

    /// Makes `folder` the active project, initializing it unless it already
    /// is one, then asks for the new request or new template dialog.
    pub(crate) fn finish_new_for(&mut self, folder: PathBuf, kind: NewKind) -> Vec<ProjectEvent> {
        let mut events = self.finish_new(folder);
        events.push(ProjectEvent::OpenNewDialog(kind));
        events
    }

    /// Makes `folder` the active project.
    fn activate(&mut self, folder: PathBuf) -> Vec<ProjectEvent> {
        self.project_root = Some(folder.clone());
        vec![ProjectEvent::Opened(folder)]
    }

    /// Sets up `folder` as a project, opens it and imports the collection at
    /// `src` into its contracts dir.
    ///
    /// # Arguments
    ///
    /// * `folder` - the folder picked for the new project, initialized unless
    ///   it already is one
    /// * `src` - the collection or spec picked first
    /// * `source` - its format
    ///
    /// # Returns
    ///
    /// `Opened(folder)` and then a status with the import result or error.
    pub(crate) fn finish_import_into_new(
        &mut self,
        folder: PathBuf,
        src: PathBuf,
        source: ImportSource,
    ) -> Vec<ProjectEvent> {
        // An Err means the folder is already a project, which is opened as is.
        let _ = data::init(&folder);
        let mut events = self.activate(folder);
        let status = match self.locate() {
            Ok(()) => match self.root.clone() {
                Some(root) => import_status(data::import(source, &src, &root)),
                None => "no project to import into".to_string(),
            },
            Err(e) => format!("import error: {e}"),
        };
        events.push(ProjectEvent::Status(status));
        events
    }

    /// Imports a Postman collection or OpenAPI spec into the project via
    /// apic-core's converter, which writes contracts confined to the working
    /// dir and never overwrites.
    fn finish_import(&mut self, src: PathBuf, source: ImportSource) -> Vec<ProjectEvent> {
        let Some(root) = self.root.clone() else {
            return vec![ProjectEvent::Status("no project to import into".into())];
        };
        match data::import(source, &src, &root) {
            Ok(counts) => vec![
                ProjectEvent::ContractsChanged,
                ProjectEvent::Status(import_status(Ok(counts))),
            ],
            Err(e) => vec![ProjectEvent::Status(format!("import error: {e}"))],
        }
    }

    /// Sets `apic_dir` and `root` from `project_root`, clearing both when no
    /// project is open.
    ///
    /// # Errors
    ///
    /// Returns the config error text when the project config does not read,
    /// with `root` cleared and `apic_dir` still set.
    pub(crate) fn locate(&mut self) -> Result<(), String> {
        let Some(project_root) = self.project_root.clone() else {
            self.apic_dir = None;
            self.root = None;
            return Ok(());
        };
        self.apic_dir = Some(project_root.join(".apic"));
        match data::contracts_root(&project_root) {
            Ok(contracts_root) => {
                self.root = Some(contracts_root);
                Ok(())
            }
            Err(err) => {
                self.root = None;
                Err(err)
            }
        }
    }
}

/// The status line for an import: how many contracts and warnings, or
/// the converter's error.
fn import_status(result: Result<(usize, usize), String>) -> String {
    match result {
        Ok((written, 0)) => format!("imported {written} contract(s)"),
        Ok((written, warnings)) => {
            format!("imported {written} contract(s), {warnings} warning(s)")
        }
        Err(e) => format!("import error: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::app::test_support::{git_available, project_fixture, tempdir};

    #[test]
    fn opening_a_folder_without_apic_is_refused() {
        let folder = tempdir();
        std::fs::write(folder.join("contract.json"), "{}").unwrap();
        let open = PathBuf::from("/already/open");
        let mut state = ProjectState {
            project_root: Some(open.clone()),
            ..ProjectState::default()
        };

        let events = state.finish_open(folder.clone());

        assert!(events.is_empty(), "a refusal opens nothing: {events:?}");
        assert!(
            state
                .refusal
                .as_deref()
                .is_some_and(|r| r.starts_with("Not an apic project")),
            "the refusal must be shown in the popup"
        );
        state.handle(ProjectAction::DismissRefusal, &egui::Context::default());
        assert!(state.refusal.is_none(), "dismissing closes the popup");
        assert_eq!(state.project_root, Some(open), "the open project stays");
        assert!(
            !folder.join(".apic").exists(),
            "Open must never initialize a folder"
        );
    }

    #[test]
    fn opening_a_project_reports_opened() {
        if !git_available() {
            return;
        }
        let root = project_fixture();
        let mut state = ProjectState::default();

        let events = state.finish_open(root.clone());

        assert_eq!(events, vec![ProjectEvent::Opened(root.clone())]);
        assert_eq!(state.project_root, Some(root));
    }

    /// Writes a one-request Postman v2.1 collection and returns its path.
    fn postman_collection(dir: &std::path::Path) -> PathBuf {
        let src = dir.join("collection.json");
        std::fs::write(
            &src,
            r#"{
              "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
              "item": [
                { "name": "List users",
                  "request": { "method": "GET", "url": { "raw": "https://api.example.com/users" } },
                  "response": [] }
              ]
            }"#,
        )
        .unwrap();
        src
    }

    #[test]
    fn import_without_a_project_initializes_and_opens_the_folder() {
        let src = postman_collection(&tempdir());
        let folder = tempdir();
        let mut state = ProjectState::default();

        let events = state.finish_import_into_new(folder.clone(), src, ImportSource::Postman);

        assert_eq!(events.first(), Some(&ProjectEvent::Opened(folder.clone())));
        assert!(
            matches!(events.get(1), Some(ProjectEvent::Status(s)) if s.starts_with("imported 1 contract")),
            "{events:?}"
        );
        assert!(data::has_config(&folder), "the folder must be a project");
        assert_eq!(state.project_root, Some(folder.clone()));
        assert_eq!(state.apic_dir, Some(folder.join(".apic")));
        assert!(state.root.is_some(), "the contracts dir is located");
    }

    #[test]
    fn import_without_a_project_writes_the_contracts() {
        let src = postman_collection(&tempdir());
        let folder = tempdir();
        let mut state = ProjectState::default();

        state.finish_import_into_new(folder.clone(), src, ImportSource::Postman);

        let root = state.root.clone().expect("contracts dir located");
        let mut contracts = Vec::new();
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.file_name().is_some_and(|n| n == ".apic") {
                    continue;
                }
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "json") {
                    contracts.push(path);
                }
            }
        }
        assert_eq!(contracts.len(), 1, "{contracts:?}");
        let text = std::fs::read_to_string(&contracts[0]).unwrap();
        assert!(text.contains("https://api.example.com/users"), "{text}");
    }

    #[test]
    fn openapi_import_without_a_project_writes_the_contracts() {
        let src = tempdir().join("spec.yaml");
        std::fs::write(
            &src,
            "openapi: 3.0.0\npaths:\n  /users:\n    get:\n      tags: [users]\n      operationId: listUsers\n      responses:\n        '200':\n          description: ok\n",
        )
        .unwrap();
        let folder = tempdir();
        let mut state = ProjectState::default();

        let events = state.finish_import_into_new(folder.clone(), src, ImportSource::OpenApi);

        assert!(
            matches!(events.get(1), Some(ProjectEvent::Status(s)) if s.starts_with("imported 1 contract")),
            "{events:?}"
        );
        let root = state.root.clone().expect("contracts dir located");
        assert!(root.join("users").join("list_users.json").is_file());
    }

    /// A project with one imported contract, using `$base` and `$token`, and a
    /// `dev` env whose local file holds a secret.
    fn exportable_project() -> (ProjectState, PathBuf) {
        let src = tempdir().join("spec.yaml");
        std::fs::write(
            &src,
            "openapi: 3.0.0\nservers:\n  - url: '{base}'\n    variables:\n      base:\n        default: ''\npaths:\n  /users:\n    get:\n      tags: [users]\n      operationId: listUsers\n      responses:\n        '200':\n          description: ok\n",
        )
        .unwrap();
        let folder = tempdir();
        let mut state = ProjectState::default();
        state.finish_import_into_new(folder.clone(), src, ImportSource::OpenApi);
        let env = folder.join(".apic").join("env");
        std::fs::create_dir_all(&env).unwrap();
        std::fs::write(env.join("dev.toml"), "base = \"https://api.example.com\"\n").unwrap();
        std::fs::write(
            env.join("dev.local.toml"),
            "base = \"https://s3cret.example.com\"\n",
        )
        .unwrap();
        (state, folder)
    }

    #[test]
    fn export_writes_the_project_with_shared_env_values_only() {
        let (mut state, _folder) = exportable_project();
        let out = tempdir().join("api.openapi.yaml");
        state.export_env = Some("dev".into());

        let events = state.finish_export(out.clone(), ImportSource::OpenApi);

        assert!(
            matches!(events.get(1), Some(ProjectEvent::Status(s)) if s.starts_with("exported 1 contract")),
            "{events:?}"
        );
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("openapi: 3.0.3"), "{text}");
        assert!(text.contains("https://api.example.com"), "{text}");
        assert!(
            !text.contains("s3cret"),
            "local env values must never be exported"
        );
        assert!(state.export_env.is_none(), "the held env is dropped");
    }

    #[test]
    fn postman_export_writes_a_collection() {
        let (mut state, _folder) = exportable_project();
        let out = tempdir().join("api.postman.json");

        state.finish_export(out.clone(), ImportSource::Postman);

        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("collection/v2.1.0"), "{text}");
        assert!(text.contains("\"name\": \"users\""), "{text}");
    }

    #[test]
    fn cancelling_the_folder_pick_changes_nothing() {
        let src = postman_collection(&tempdir());
        let mut state = ProjectState {
            import_src: Some((src, ImportSource::Postman)),
            ..ProjectState::default()
        };

        let events = state.cancel_pick();

        assert!(events.is_empty(), "{events:?}");
        assert!(state.import_src.is_none(), "the held collection is dropped");
        assert!(state.project_root.is_none());
        assert!(state.root.is_none());
        assert!(state.pending.is_none());
        assert_eq!(state.idle_status(), "No project open. Use Open or New.");
    }

    #[test]
    fn new_for_a_plain_folder_initializes_opens_and_asks_for_the_dialog() {
        let folder = tempdir();
        let mut state = ProjectState::default();

        let events = state.finish_new_for(folder.clone(), NewKind::Request);

        assert_eq!(
            events,
            vec![
                ProjectEvent::Opened(folder.clone()),
                ProjectEvent::OpenNewDialog(NewKind::Request),
            ]
        );
        assert!(data::has_config(&folder), "the folder must be a project");
        assert_eq!(state.project_root, Some(folder));
    }

    #[test]
    fn new_for_an_existing_project_keeps_its_config() {
        if !git_available() {
            return;
        }
        let root = project_fixture();
        let config = root.join(".apic").join("config.toml");
        let before = std::fs::read_to_string(&config).unwrap();
        let mut state = ProjectState::default();

        let events = state.finish_new_for(root.clone(), NewKind::Template);

        assert_eq!(
            events,
            vec![
                ProjectEvent::Opened(root.clone()),
                ProjectEvent::OpenNewDialog(NewKind::Template),
            ]
        );
        assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
        assert_eq!(state.project_root, Some(root));
    }

    #[test]
    fn picked_new_target_opens_the_folder_and_asks_for_the_dialog() {
        let folder = tempdir();
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Some(folder.clone())).unwrap();
        let mut state = ProjectState {
            pending: Some((PickKind::NewTarget(NewKind::Request), rx)),
            ..ProjectState::default()
        };

        let events = state.poll(&egui::Context::default());

        assert_eq!(
            events,
            vec![
                ProjectEvent::Opened(folder.clone()),
                ProjectEvent::OpenNewDialog(NewKind::Request),
            ]
        );
        assert!(state.pending.is_none());
    }

    #[test]
    fn cancelled_new_target_pick_opens_nothing() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(None).unwrap();
        let mut state = ProjectState {
            pending: Some((PickKind::NewTarget(NewKind::Request), rx)),
            ..ProjectState::default()
        };

        let events = state.poll(&egui::Context::default());

        assert!(
            events.iter().all(|e| matches!(e, ProjectEvent::Status(_))),
            "{events:?}"
        );
        assert!(state.project_root.is_none());
        assert!(state.pending.is_none());
    }
}
