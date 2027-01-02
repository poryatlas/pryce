use crate::fs;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{fmt, io, process::ExitCode};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    InvalidArguments,
    ScanFailed,
    ConfigUnreadable,
    ProfileMissing,
    ConfigPath,
    ConfigInvalid,
    CapacityExceeded,
    NativeCapacity,
    ProjectInvalidPath,
    ProjectUnreadable,
    ProjectInvalidConfig,
    ProjectIdCollision,
    ProjectOverlayConflict,
    ProjectOverlayAbsent,
    ProjectOverlayRestore,
    Ownership,
    PublicationUnchecked,
    OccupiedOutput,
    OutputPathUnreadable,
    PublicationMoved,
    PublicationDamaged,
    PublicationIncomplete,
    RecoveryConflict,
    PublicationOther,
    CleanupFailed,
    CleanupPartial,
    InstallConflict,
    InstallPolicy,
    InstallProxy,
    InstallTool,
    PiUnavailable,
    NativeMissingRow,
    NativeEditedRow,
    NativeCaseConflict,
    NativeAuthFormat,
    NativeModelsFormat,
    NativeReceipt,
    NativeBinding,
    CredentialUnavailable,
    ProxyUnavailable,
    NoRecoveryTarget,
    RecoveryEvidence,
    OperationFailed,
    Reported,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Failure {
    pub reason: Reason,
    pub detail: String,
}

pub type Checked<T> = std::result::Result<T, Failure>;

pub trait MapReason<T> {
    fn reason(self, reason: Reason) -> Checked<T>;
}

impl<T> MapReason<T> for std::result::Result<T, String> {
    fn reason(self, reason: Reason) -> Checked<T> {
        self.map_err(|detail| reason.err(detail))
    }
}

pub trait IoReason<T> {
    fn io_err(self, reason: Reason, label: &str) -> Checked<T>;
}

impl<T> IoReason<T> for io::Result<T> {
    fn io_err(self, reason: Reason, label: &str) -> Checked<T> {
        self.map_err(|error| reason.io(label, error))
    }
}

pub trait OrFail<T> {
    fn or_fail(self, reason: Reason, detail: impl Into<String>) -> Checked<T>;
}

impl<T> OrFail<T> for Option<T> {
    fn or_fail(self, reason: Reason, detail: impl Into<String>) -> Checked<T> {
        self.ok_or_else(|| reason.err(detail))
    }
}

impl Reason {
    pub fn err(self, detail: impl Into<String>) -> Failure {
        Failure {
            reason: self,
            detail: detail.into(),
        }
    }

    pub fn fail<T>(self, detail: impl Into<String>) -> Checked<T> {
        Err(self.err(detail))
    }

    pub fn check(self, ok: bool, detail: impl Into<String>) -> Checked<()> {
        if ok { Ok(()) } else { self.fail(detail) }
    }

    pub fn io(self, label: &str, error: io::Error) -> Failure {
        self.err(fs::error(label, error))
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidArguments => "invalid_arguments",
            Self::ScanFailed => "scan_failed",
            Self::ConfigUnreadable => "config_unreadable",
            Self::ProfileMissing | Self::ConfigPath | Self::ConfigInvalid => "config_invalid",
            Self::CapacityExceeded | Self::NativeCapacity => "capacity_exceeded",
            Self::ProjectInvalidPath
            | Self::ProjectUnreadable
            | Self::ProjectInvalidConfig
            | Self::ProjectIdCollision => "project_invalid",
            Self::ProjectOverlayConflict
            | Self::ProjectOverlayAbsent
            | Self::ProjectOverlayRestore => "project_conflict",
            Self::Ownership => "ownership_conflict",
            Self::PublicationUnchecked => "publication_unchecked",
            Self::OccupiedOutput
            | Self::OutputPathUnreadable
            | Self::PublicationMoved
            | Self::PublicationDamaged
            | Self::PublicationIncomplete
            | Self::RecoveryConflict
            | Self::PublicationOther => "publication_invalid",
            Self::CleanupFailed | Self::CleanupPartial => "cleanup_failed",
            Self::InstallConflict => "installation_conflict",
            Self::InstallPolicy | Self::InstallProxy | Self::InstallTool => "installation_failed",
            Self::PiUnavailable => "pi_unavailable",
            Self::NativeMissingRow
            | Self::NativeEditedRow
            | Self::NativeCaseConflict
            | Self::NativeAuthFormat
            | Self::NativeModelsFormat
            | Self::NativeReceipt
            | Self::NativeBinding => "native_conflict",
            Self::CredentialUnavailable => "credential_unavailable",
            Self::ProxyUnavailable => "proxy_unavailable",
            Self::NoRecoveryTarget | Self::RecoveryEvidence => "recovery_unavailable",
            Self::OperationFailed | Self::Reported => "operation_failed",
        }
    }

    pub fn remedy(self) -> &'static str {
        match self {
            Self::InvalidArguments => "Run 'pryce --help' for available options.",
            Self::ScanFailed => "Check the configured Profile directories and rerun 'pryce show'.",
            Self::ConfigUnreadable => {
                "Check the source paths and use regular readable configuration files."
            }
            Self::ProfileMissing => {
                "Run 'pryce init <profile> --host pi' with the owning config directory."
            }
            Self::ConfigPath => {
                "Set config_dir, data_dir, tools_dir and bin_dir to valid separate paths outside protected Pryce state directories."
            }
            Self::ConfigInvalid => {
                "Check model aliases, accounts and selected assets, then run 'pryce show <profile>'."
            }
            Self::CapacityExceeded => {
                "Reduce the selected model, project or asset inputs and retry."
            }
            Self::NativeCapacity => {
                "Back up models.json, then reduce its native contents or the configured models so the merged file fits within 256 KiB."
            }
            Self::ProjectInvalidPath => {
                "Pass an existing project directory with a UTF-8 path to --project."
            }
            Self::ProjectUnreadable => {
                "Check the project configuration paths and use regular readable TOML files."
            }
            Self::ProjectInvalidConfig => {
                "Check project selectors and place proxy selection only in the L6 local project file."
            }
            Self::ProjectIdCollision => {
                "Select the original registered project directory or a distinct project root."
            }
            Self::ProjectOverlayConflict => {
                "Move the conflicting overlay aside to preserve it, then restore the original registered file if available and retry."
            }
            Self::ProjectOverlayAbsent => {
                "Move the occupying overlay entry aside to preserve it, leave the path absent, and retry."
            }
            Self::ProjectOverlayRestore => {
                "Preserve any conflicting overlay entry and restore the original registered file and identity before retrying."
            }
            Self::Ownership => "Check the owning directories or choose a distinct Profile name.",
            Self::PublicationUnchecked => {
                "Set PRYCE_DATA_DIR to the original data directory and rerun show."
            }
            Self::OccupiedOutput => "Move the conflicting entry aside before applying again.",
            Self::OutputPathUnreadable => {
                "Use real, readable directories without symlink components for Pryce managed paths, then retry."
            }
            Self::PublicationMoved | Self::PublicationDamaged => {
                "Preserve any conflicting managed output, then run 'pryce clean <profile>' with the original directories and 'pryce apply <profile>' with the desired configuration."
            }
            Self::PublicationIncomplete => {
                "Run 'pryce show <profile>' with the owning directories, then resume the recorded operation it reports."
            }
            Self::RecoveryConflict => {
                "Preserve the conflicting output and restore the original registered file or symlink before retrying recovery."
            }
            Self::PublicationOther => {
                "Run 'pryce show <profile>' with the owning config directory."
            }
            Self::CleanupFailed => {
                "Move conflicting entries aside, then retry apply, restore or clean for <profile>."
            }
            Self::CleanupPartial => {
                "Matching registered outputs were cleaned and recovery eligibility was revoked. Move the conflicting entries aside before applying again."
            }
            Self::InstallConflict => "Set tools_dir and bin_dir apart from protected Pryce paths.",
            Self::InstallPolicy => {
                "Correct the global proxy selection in config.toml or config.local.toml and its proxy definition in config.local.toml."
            }
            Self::InstallProxy => {
                "Check the global L1/L2 proxy selection, its definition in config.local.toml, and the proxy service."
            }
            Self::InstallTool => "Check npm on PATH and the default tool directory.",
            Self::PiUnavailable => {
                "Configure an executable Pi file in [hosts.pi] in config.local.toml."
            }
            Self::NativeMissingRow => {
                "Run 'pryce clean <profile>' and then 'pryce apply <profile>' with the owning configuration and data directories."
            }
            Self::NativeEditedRow => {
                "Back up the edited provider row and move it out of models.json providers, then run 'pryce clean <profile>' and 'pryce apply <profile>'."
            }
            Self::NativeCaseConflict => {
                "Back up models.json and give the case-conflicting provider row a distinct ID."
            }
            Self::NativeAuthFormat => {
                "Privately back up and repair auth.json in the native Pi root as a readable JSON object before retrying."
            }
            Self::NativeModelsFormat => {
                "Back up and repair models.json in the native Pi root as a readable JSON object with an object-valued providers field."
            }
            Self::NativeReceipt => {
                "Preserve models.json and any staged Pi model files in the native root, verify the recorded delivery, or use a separate Profile."
            }
            Self::NativeBinding => "Select a distinct Pi provider ID.",
            Self::CredentialUnavailable => "Check the selected account's credential source.",
            Self::ProxyUnavailable => {
                "Check the selected HTTP proxy service and configured candidates."
            }
            Self::NoRecoveryTarget => "Check recovery eligibility with 'pryce show <profile>'.",
            Self::RecoveryEvidence => {
                "Preserve the native root, ownership record, backups and staged files. Restore the original recorded snapshot with its original identity to retry, or use a separate Profile or data directory."
            }
            Self::OperationFailed | Self::Reported => {
                "Review the selected paths before retrying the command."
            }
        }
    }
}

impl Failure {
    pub fn reported() -> Self {
        Reason::Reported.err("")
    }

    pub fn with_detail(mut self, f: impl FnOnce(String) -> String) -> Self {
        self.detail = f(self.detail);
        self
    }
}

#[derive(Default)]
pub struct Report {
    command: &'static str,
    dry_run: bool,
    json: bool,
    profiles: Vec<Map<String, Value>>,
    current: Option<usize>,
    issues: Vec<Value>,
    text: Vec<String>,
    details: Vec<String>,
}

impl Report {
    pub fn new(command: &'static str, dry_run: bool, json: bool) -> Self {
        Self {
            command,
            dry_run,
            json,
            ..Self::default()
        }
    }

    pub fn profile(&mut self, name: &str) {
        self.current = Some(self.profiles.len());
        self.profiles
            .push(Map::from_iter([("name".into(), json!(name))]));
    }

    pub fn has_profiles(&self) -> bool {
        !self.profiles.is_empty()
    }

    pub fn end_profile(&mut self) {
        self.current = None;
    }

    pub fn heading(&mut self, text: impl fmt::Display) {
        if !self.json {
            self.text.insert(0, text.to_string());
        }
    }

    pub fn failed(&self) -> bool {
        self.issues.iter().any(|issue| issue["severity"] == "error")
    }

    pub fn line(&mut self, text: impl fmt::Display) {
        if !self.json {
            self.text.push(text.to_string());
        }
    }

    pub fn set(&mut self, key: &'static str, value: impl Serialize) {
        // Explicit projections only. Never add a key for an internal record or free-form error.
        const FIELDS: &str = concat!(
            "host config applied recovery binary credentials proxy project path paths sources ",
            "project_id project_root matched_project_root pi_version_command login_command ",
            "starter_merge installation publication cleanup recovery_target launcher_path ",
            "locator_path spec_path project_paths asset_paths models_path",
        );
        if FIELDS.split_ascii_whitespace().any(|field| field == key)
            && let Some(current) = self.current
            && let Ok(value) = serde_json::to_value(value)
        {
            self.profiles[current].insert(key.into(), value);
        }
    }

    pub fn problem(&mut self, reason: Reason, text: &str) {
        if reason == Reason::Reported {
            return;
        }
        let name = self
            .current
            .and_then(|index| self.profiles[index]["name"].as_str())
            .unwrap_or("<profile>");
        let remedy = reason.remedy().replace("<profile>", name);
        let mut detail = text.replace("<profile>", name);
        if matches!(
            reason,
            Reason::RecoveryEvidence | Reason::ProjectIdCollision
        ) && !detail.contains(&remedy)
        {
            detail = format!("{detail} {remedy}");
        }
        self.fault(reason.code(), &remedy, &detail);
    }

    pub fn failure(&mut self, failure: &Failure) {
        self.problem(failure.reason, &failure.detail);
    }

    pub fn fault(&mut self, code: &'static str, remedy: &str, text: &str) {
        self.issue(code, "error", remedy, text);
    }

    pub fn issue(&mut self, code: &'static str, severity: &'static str, remedy: &str, text: &str) {
        let mut issue = json!({ "code": code, "severity": severity, "remedy": remedy });
        if let Some(current) = self.current {
            issue["profile"] = self.profiles[current]["name"].clone();
        }
        if !self.json {
            let line = match (self.command, issue.get("profile").and_then(Value::as_str)) {
                ("list", Some(name)) => format!("pryce: {name}: {text}"),
                _ => format!("pryce: {text}"),
            };
            self.details.push(line);
        }
        self.issues.push(issue);
    }

    fn render(self, code: u8) -> ExitCode {
        if self.json {
            let doc = json!({
                "schema_version": 1,
                "pryce_version": env!("CARGO_PKG_VERSION"),
                "command": self.command,
                "dry_run": self.dry_run,
                "ok": code == 0,
                "profiles": self.profiles,
                "issues": self.issues,
            });
            println!("{doc}");
        } else {
            let text = self
                .text
                .into_iter()
                .chain(self.details)
                .collect::<Vec<_>>()
                .join("\n");
            if code == 0 {
                println!("{text}");
            } else {
                eprintln!("{text}");
            }
        }
        ExitCode::from(code)
    }

    pub fn invalid(mut self) -> ExitCode {
        let reason = Reason::InvalidArguments;
        let remedy = reason.remedy();
        self.fault(
            reason.code(),
            remedy,
            &format!("invalid arguments. Use a safe Profile name and the supported command options. {remedy}"),
        );
        self.render(2)
    }

    pub fn finish(mut self, result: Checked<()>) -> ExitCode {
        match result {
            Ok(()) => self.render(0),
            Err(failure) => {
                self.failure(&failure);
                self.render(1)
            }
        }
    }
}
