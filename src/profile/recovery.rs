use super::*;

pub(super) const OWNER_VERSION: u32 = 2;
const SNAPSHOT: &str = "Profile recovery snapshot";
const CONFLICT: &str = "Recovery found conflicting managed output. Preserve the reported entry and restore its recorded identity before retrying.";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SnapshotRef {
    token: String,
    id: Identity,
    checksum: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    local: bool,
}

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    Apply,
    Restore,
    Unregister,
    Clean,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Transaction {
    kind: Kind,
    before: Option<SnapshotRef>,
    project: Option<String>,
    assets: Option<String>,
    #[serde(default)]
    missing_target: Vec<String>,
    #[serde(default)]
    omit_overlay: bool,
    #[serde(default)]
    delivered: bool,
    #[serde(default)]
    native: Option<NativeReceipt>,
    #[serde(default)]
    reverse: Option<NativeReceipt>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NativeReceipt {
    token: String,
    id: Identity,
    checksum: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    token: String,
    owner: Owner,
    project: Option<String>,
    missing_overlay: bool,
    older: Option<SnapshotRef>,
    missing_native: Vec<String>,
}

impl Snapshot {
    fn staging_base(&self, owner: &Owner) -> Owner {
        let mut base = self.owner.clone();
        base.backup.clone_from(&owner.backup);
        base
    }

    fn previous_overlay(&self, id: &str) -> Checked<Option<Output>> {
        if self.missing_overlay && self.project.as_deref() == Some(id) {
            Ok(None)
        } else {
            self.owner.expected.overlay_output(id)
        }
    }
}

fn bounded(bytes: Vec<u8>, label: &str, reason: Reason) -> Checked<Vec<u8>> {
    if bytes.len() as u64 > fs::FILE_LIMIT {
        return reason.fail(format!("capacity error: {label} would exceed 256 KiB. Select fewer or smaller assets or project inputs."));
    }
    Ok(bytes)
}

pub(super) fn owner_bytes(owner: &Owner) -> Checked<Vec<u8>> {
    let bytes = if owner.version == VERSION {
        json(owner).reason(OperationFailed)?
    } else {
        serde_json::to_vec(owner)
            .ok()
            .or_fail(OperationFailed, "cannot encode Profile ownership record")?
    };
    bounded(bytes, "Profile ownership record", CapacityExceeded)
}

fn snapshot_path(spec: &Spec, token: &str, local: bool) -> PathBuf {
    if local {
        owner_dir(&spec.data_dir, &spec.profile).join(format!(".before-{token}.json"))
    } else {
        spec.data_dir
            .join("compiled/backups/last")
            .join(&spec.profile)
            .join(format!("{token}.json"))
    }
}

impl SnapshotRef {
    fn contents(&self, dir: &Dir, path: &Path, reason: Reason) -> Checked<Option<Vec<u8>>> {
        match fs::read_verified(&entry(dir, path), self.id, self.checksum)
            .io_err(reason, SNAPSHOT)?
        {
            fs::Verified::Absent => Ok(None),
            fs::Verified::Valid(bytes) => Ok(Some(bytes)),
            fs::Verified::Changed => reason
                .fail("Profile recovery snapshot changed or conflicts with its ownership record."),
        }
    }

    fn path(&self, owner: &Owner) -> PathBuf {
        snapshot_path(&owner.expected, &self.token, self.local)
    }

    fn read(&self, owner: &Owner) -> Checked<Snapshot> {
        let path = self.path(owner);
        let invalid =
            "Profile recovery snapshot is missing or conflicts with its ownership record.";
        let dir = open_dir(parent(&path), false, RecoveryEvidence, SNAPSHOT)?
            .or_fail(RecoveryEvidence, invalid)?;
        let bytes = self
            .contents(&dir, &path, RecoveryEvidence)?
            .or_fail(RecoveryEvidence, invalid)?;
        let snapshot: Snapshot = serde_json::from_slice(&bytes)
            .ok()
            .or_fail(RecoveryEvidence, invalid)?;
        let prior = &snapshot.owner;
        prior
            .validate(
                &owner.expected.data_dir,
                &owner.profile,
                Some(&owner.config_dir),
            )
            .map_err(|failure| RecoveryEvidence.err(failure.detail))?;
        let bad = snapshot.token != self.token
            || prior.state == State::Publishing
            || prior.backup.is_some()
            || prior.retired.is_some()
            || prior.native_before.is_some()
            || !prior.expected.same_paths(&owner.expected)
            || (prior.state == State::Published && prior.root_id != owner.root_id)
            || (snapshot.missing_overlay
                && snapshot
                    .project
                    .as_ref()
                    .is_none_or(|id| !prior.expected.projects.contains_key(id)))
            || snapshot
                .older
                .as_ref()
                .is_some_and(|older| older.local || !fs::valid_token(&older.token))
            || snapshot
                .missing_native
                .iter()
                .any(|id| !prior.expected.plan.owners.contains_key(id));
        RecoveryEvidence.check(!bad, invalid)?;
        Ok(snapshot)
    }

    fn prune(&self, owner: &Owner, dry_run: bool) -> Checked<()> {
        let path = self.path(owner);
        let Some(dir) = open_dir(parent(&path), false, CleanupFailed, SNAPSHOT)? else {
            return Ok(());
        };
        if self.contents(&dir, &path, CleanupFailed)?.is_some() && !dry_run {
            dir.remove_file(&entry(&dir, &path))
                .io_err(CleanupFailed, SNAPSHOT)?;
        }
        Ok(())
    }
}

pub(super) struct UndoPlan {
    target: Snapshot,
    prepared: Prepared,
}

fn without_rows(mut plan: Plan, absent: &[String]) -> Plan {
    plan.models.retain(|(_, model)| {
        plan.accounts
            .get(&model.account)
            .is_none_or(|account| !absent.contains(&account.provider))
    });
    plan
}

fn native_conflict<'a, I: Iterator<Item = &'a String> + Clone>(
    plan: &'a Plan,
    ids: I,
) -> Option<&'a str> {
    plan.accounts.values().find_map(|account| {
        (account.mode == resolve::Mode::Native
            && ids
                .clone()
                .any(|id| id.eq_ignore_ascii_case(&account.provider)))
        .then_some(account.provider.as_str())
    })
}

pub(super) fn check_binding(before: &Plan, after: &Plan) -> Checked<()> {
    if let Some(provider) = native_conflict(before, after.owners.keys()) {
        return NativeBinding.fail(format!("Pi provider ID {provider} is needed by the previous native publication. Choose a new custom provider ID."));
    }
    Ok(())
}

pub(super) struct Prepared {
    next: Owner,
    before: Snapshot,
    bytes: Vec<u8>,
}

impl Prepared {
    pub(super) fn apply(
        desired: &Desired,
        previous: Option<&Owner>,
        native: Option<pi::ModelChange>,
    ) -> Checked<Self> {
        if let Some(change) = &native {
            check_native_reverse(change)
                .map_err(|failure| failure.with_detail(|e| desired.spec.native_error(e)))?;
        }
        let missing = pi::absent(&desired.spec.root, &desired.before)?;
        let prepared = Self::new(
            desired.spec.clone(),
            previous,
            Kind::Apply,
            desired.project.clone(),
            desired.assets.clone(),
            missing,
        )?;
        prepared.check_capacity()?;
        Ok(prepared)
    }

    fn new(
        spec: Spec,
        previous: Option<&Owner>,
        kind: Kind,
        project: Option<String>,
        asset: Option<AssetGeneration>,
        missing_native: Vec<String>,
    ) -> Checked<Self> {
        if let Some(generation) = &asset {
            spec.validate_assets(generation, kind == Kind::Apply)?;
            for (output, _) in generation.outputs(&spec) {
                if output.check().reason(OutputPathUnreadable)? != Found::Absent {
                    return OccupiedOutput.fail(format!(
                        "compiled asset target at {:?} is occupied. Move the conflicting entry aside and retry the operation.",
                        output.path
                    ));
                }
            }
        }
        let token = fs::token();
        open_dir(
            parent(&snapshot_path(&spec, &token, kind == Kind::Unregister)),
            false,
            OutputPathUnreadable,
            SNAPSHOT,
        )?;
        let mut prior = previous
            .cloned()
            .unwrap_or_else(|| Owner::idle(spec.clone(), token.clone()));
        if prior.state == State::Idle {
            let plan = previous
                .map(Owner::native_plan)
                .transpose()?
                .cloned()
                .unwrap_or_default();
            prior.expected = Spec {
                plan,
                projects: BTreeMap::new(),
                generation: None,
                ..spec.clone()
            };
            prior.outputs = OutputIds::default();
            prior.native_before = None;
            prior.native_stage = None;
        }
        let backup = prior.backup.take();
        prior.retired = None;
        prior.assets.drain(..prior.assets.len().saturating_sub(2));
        let mut missing_overlay = false;
        if let Some(id) = &project
            && let Some(output) = prior.expected.overlay_output(id)?
        {
            missing_overlay = output.check_overlay()?;
        }
        let before = Snapshot {
            token: token.clone(),
            owner: prior.clone(),
            project: project.clone(),
            missing_overlay,
            missing_native,
            older: backup.clone().filter(|_| kind == Kind::Apply),
        };
        let raw = serde_json::to_vec(&before)
            .ok()
            .or_fail(OperationFailed, "cannot encode Profile recovery snapshot")?;
        let bytes = bounded(raw, SNAPSHOT, CapacityExceeded)?;
        let mut next = prior;
        next.version = OWNER_VERSION;
        next.state = State::Publishing;
        next.expected = spec;
        next.publication = token.clone();
        next.outputs.spec = None;
        next.backup = backup;
        if before.owner.state == State::Idle {
            let root = root_identity(&next.expected.root)?;
            Ownership.check(root.is_none() || root == next.root_id, ROOT_CONFLICT)?;
            next.root_id = root;
        }
        let before_ref = SnapshotRef {
            token,
            id: Identity::MAX,
            checksum: u64::MAX,
            local: kind == Kind::Unregister,
        };
        next.transaction = Some(Transaction {
            kind,
            before: Some(before_ref),
            project,
            assets: asset.as_ref().map(|generation| generation.token.clone()),
            ..Transaction::default()
        });
        if let Some(asset) = asset {
            next.assets.push(asset);
        }
        Ok(Self {
            next,
            before,
            bytes,
        })
    }

    fn check_capacity(&self) -> Checked<()> {
        let mut worst = self.next.clone();
        let max = Some(Identity::MAX);
        worst.root_id = max;
        worst.outputs = OutputIds {
            spec: max,
            launcher: max,
            locator: max,
        };
        let receipt = NativeReceipt {
            token: format!("{}-{}", u32::MAX, u128::MAX),
            id: Identity::MAX,
            checksum: u64::MAX,
        };
        let tx = worst.transaction.as_mut().expect("transaction");
        tx.native = Some(receipt.clone());
        tx.reverse = Some(receipt);
        if let Some(id) = &tx.project
            && let Some(project) = worst.expected.projects.get_mut(id)
        {
            project.receipt = max;
        }
        if let Some(token) = &tx.assets
            && let Some(asset) = worst.assets.iter_mut().find(|asset| &asset.token == token)
        {
            for file in asset.files.values_mut() {
                file.id = max;
            }
        }
        bounded(
            json(&worst.expected).reason(OperationFailed)?,
            "Launch spec",
            CapacityExceeded,
        )?;
        for project in worst.expected.projects.values() {
            bounded(
                json(&project.overlay).reason(OperationFailed)?,
                "Project overlay",
                CapacityExceeded,
            )?;
        }
        owner_bytes(&worst)?;
        let mut reverse = self.before.owner.clone();
        reverse.version = OWNER_VERSION;
        reverse.root_id = max;
        reverse.backup.clone_from(&worst.backup);
        reverse.merge_bindings(&worst.expected.plan, &worst.bindings)?;
        owner_bytes(&reverse).map(|_| ())
    }

    pub(super) fn execute(mut self, dir: &Dir, is_new: bool, report: &mut Report) -> Checked<()> {
        let local = self.next.tx().kind == Kind::Unregister;
        let path = snapshot_path(&self.next.expected, &self.next.publication, local);
        let backup_dir = create_dir(parent(&path), OperationFailed, SNAPSHOT)?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("valid snapshot name");
        fs::write_atomic(&backup_dir, name, &self.bytes, true).io_err(OperationFailed, SNAPSHOT)?;
        let id = fs::file_identity(&entry(&backup_dir, &path))
            .io_err(OperationFailed, SNAPSHOT)?
            .or_fail(RecoveryEvidence, "Profile recovery snapshot is missing")?;
        let token = self.next.publication.clone();
        self.next.tx_mut().before = Some(SnapshotRef {
            token,
            id,
            checksum: fs::fnv64(&self.bytes),
            local,
        });
        self.next.write(dir, is_new)?;
        self.next.run_forward(dir, &self.before, report)
    }
}

impl Output {
    fn conflict(&self) -> Failure {
        self.conflict_for(ProjectOverlayRestore)
    }

    fn conflict_for(&self, overlay_reason: Reason) -> Failure {
        if self.label == OVERLAY {
            self.overlay_failure(overlay_reason, None)
        } else {
            RecoveryConflict.err(format!("{CONFLICT} {} at {:?}.", self.label, self.path))
        }
    }

    fn transfer(
        &self,
        old: Option<&Self>,
        token: &str,
        reverse: bool,
        dry_run: bool,
    ) -> Checked<()> {
        enum Step {
            Sync,
            Publish,
            Exchange,
            RemoveLive,
            RestoreAndDiscard,
            DiscardStage,
        }

        // No live rename was authorized before the receipt. An unregistered staging entry is untouched.
        if reverse && self.id.is_none() {
            return match old {
                Some(old) if old.check().reason(OutputPathUnreadable)? != Found::Matching => {
                    Err(old.conflict())
                }
                _ => Ok(()),
            };
        }
        let Some(dir) = open_dir(parent(&self.path), false, OutputPathUnreadable, self.label)?
        else {
            return if (reverse || dry_run && self.id.is_none()) && old.is_none() {
                Ok(())
            } else {
                Err(self.conflict())
            };
        };
        let path = entry(&dir, &self.path);
        let stage = dir.entry(self.stage_name(token));
        let check = |output: &Self, target: &Path| {
            output
                .check_at(target, false)
                .io_err(OutputPathUnreadable, output.label)
        };
        let (new, staged) = (check(self, &path)?, check(self, &stage)?);
        let (live_old, staged_old) = (
            old.map(|old| check(old, &path)).transpose()?,
            old.map(|old| check(old, &stage)).transpose()?,
        );
        use Found::*;
        let step = match (reverse, new, staged, live_old, staged_old) {
            (false, Matching, Absent, None, None)
            | (false, Matching, Replaced, _, Some(Matching))
            | (true, Absent, Absent, None, None)
            | (true, Replaced, Absent, Some(Matching), _) => Step::Sync,
            (false, Absent, Absent, None, None) | (false, Replaced, Absent, Some(Matching), _)
                if dry_run && self.id.is_none() =>
            {
                return Ok(());
            }
            (false, Absent, Matching, None, None) => Step::Publish,
            (false, Replaced, Matching, Some(Matching), _) => Step::Exchange,
            (true, Matching, Absent, None, None) => Step::RemoveLive,
            (true, Matching, Replaced, _, Some(Matching)) => Step::RestoreAndDiscard,
            (true, Absent, Matching, None, None)
            | (true, Replaced, Matching, Some(Matching), _) => Step::DiscardStage,
            (_, Replaced, staged @ (Absent | Matching), None, None)
                if staged == Matching || reverse || self.id.is_none() =>
            {
                return Err(self.conflict_for(ProjectOverlayAbsent));
            }
            _ => return Err(self.conflict()),
        };
        if dry_run {
            return Ok(());
        }
        let remove_stage = || -> io::Result<()> {
            if self.check_at(&stage, false)? != Found::Matching {
                return Err(io::Error::other(self.conflict().detail));
            }
            dir.remove_file(&stage)
        };
        match step {
            Step::Sync => dir.sync(),
            Step::Publish => fs::publish_file(&stage, &path).and_then(|()| dir.sync()),
            Step::Exchange => fs::exchange(&stage, &path).and_then(|()| dir.sync()),
            Step::RemoveLive => dir.remove_file(&path),
            Step::RestoreAndDiscard => fs::exchange(&stage, &path)
                .and_then(|()| dir.sync())
                .and_then(|()| remove_stage()),
            Step::DiscardStage => remove_stage(),
        }
        .io_err(OperationFailed, self.label)
    }
}

fn check_native_reverse(change: &pi::ModelChange) -> Checked<()> {
    let mut file: serde_json::Map<String, serde_json::Value> = match change.original.as_deref() {
        Some(bytes) if !bytes.iter().all(u8::is_ascii_whitespace) => serde_json::from_slice(bytes)
            .ok()
            .or_fail(NativeModelsFormat, "invalid models.json")?,
        _ => Default::default(),
    };
    file.entry("providers")
        .or_insert_with(|| serde_json::json!({}));
    let bytes = serde_json::to_vec_pretty(&file)
        .ok()
        .or_fail(NativeModelsFormat, "cannot encode Pi models.json")?;
    bounded(bytes, "Reverse models.json", NativeCapacity).map(|_| ())
}

impl NativeReceipt {
    fn staged(&self, root: &Path) -> Checked<Option<(Dir, PathBuf)>> {
        let Some((dir, path)) = pi::staged(root, &self.token, self.id)? else {
            return Ok(None);
        };
        self.verify(&path)?;
        Ok(Some((dir, path)))
    }

    fn verify(&self, path: &Path) -> Checked<()> {
        if pi::model_identity(path)? != Some(self.id)
            || !fs::read(path)
                .is_ok_and(|bytes| bytes.is_some_and(|bytes| fs::fnv64(&bytes) == self.checksum))
            || pi::model_identity(path)? != Some(self.id)
        {
            return Reason::NativeReceipt.fail(
                "staged models.json changed. Preserve it and resolve its contents before retrying.",
            );
        }
        Ok(())
    }

    fn discard(&self, dir: &Dir, path: &Path) -> Checked<()> {
        self.verify(path)?;
        dir.remove_file(path)
            .io_err(NativeModelsFormat, "cannot remove staged models.json")
    }
}

fn tx_native_error(failure: Failure) -> Failure {
    if matches!(failure.reason, NativeMissingRow | NativeEditedRow) {
        Reason::NativeReceipt.err(
            "models.json changed during an interrupted Profile transaction. Preserve models.json and any staged Pi model files, restore the expected managed rows before retrying recovery, or use a separate Profile.",
        )
    } else {
        failure
    }
}

fn check_tx_models(root: &Path, from: &Plan, to: &Plan) -> Checked<Option<pi::ModelChange>> {
    pi::diff(root, from, to, false).map_err(tx_native_error)
}

fn check_absent_overlay(path: PathBuf) -> Checked<()> {
    Output::file(OVERLAY, path, Vec::new(), None)
        .check_overlay()
        .map(|_| ())
}

fn publication(report: &mut Report, kind: Kind, before: &Snapshot) {
    report.set(
        "publication",
        if before.owner.state == State::Idle {
            "published"
        } else {
            "updated"
        },
    );
    if kind == Kind::Restore {
        report.set("recovery", "none");
    }
}

fn discard_old_stage(output: &Output, token: &str, dry_run: bool) -> Checked<()> {
    let Some(dir) = open_dir(parent(&output.path), false, CleanupFailed, output.label)? else {
        return Ok(());
    };
    let path = dir.entry(output.stage_name(token));
    match output
        .check_at(&path, false)
        .io_err(CleanupFailed, output.label)?
    {
        Found::Absent => Ok(()),
        Found::Matching if dry_run => Ok(()),
        Found::Matching => dir.remove_file(&path).io_err(CleanupFailed, output.label),
        Found::Replaced => CleanupFailed.fail(format!(
            "expired publication output conflict: {}",
            output.conflict().detail
        )),
    }
}

fn restore_project(now: &Spec, target: &Spec, missing: Option<&str>) -> Checked<Option<String>> {
    let mut changed: Vec<_> = now
        .projects
        .keys()
        .chain(target.projects.keys())
        .filter(|id| {
            now.projects.get(*id) != target.projects.get(*id) || Some(id.as_str()) == missing
        })
        .collect();
    changed.sort_unstable();
    changed.dedup();
    if changed.len() > 1 {
        return RecoveryEvidence.fail("Profile recovery snapshot disagrees with multiple project registrations. Check the recorded Profile identity.");
    }
    Ok(changed.first().map(|id| (*id).clone()))
}

fn finish_early(
    dir: &Dir,
    early: Option<(&Owner, &Snapshot)>,
    prepared: Prepared,
    dry_run: bool,
    report: &mut Report,
) -> Checked<()> {
    if !dry_run {
        if let Some((owner, before)) = early {
            owner.transfer_outputs(before, true, false, None)?;
        }
        prepared.execute(dir, false, report)?;
    }
    Ok(())
}

impl Owner {
    fn idle(spec: Spec, publication: String) -> Self {
        Self {
            version: OWNER_VERSION,
            config_dir: spec.config_dir.clone(),
            profile: spec.profile.clone(),
            host: spec.host.clone(),
            expected: spec,
            publication,
            ..Self::default()
        }
    }

    fn tx(&self) -> &Transaction {
        self.transaction.as_ref().expect("transaction")
    }

    fn tx_mut(&mut self) -> &mut Transaction {
        self.transaction.as_mut().expect("transaction")
    }

    pub(super) fn incomplete(&self) -> String {
        let action = match self.transaction.as_ref().map(|tx| tx.kind) {
            Some(Kind::Apply | Kind::Restore) => format!("apply {} --restore", self.profile),
            Some(Kind::Unregister) => {
                format!("clean {} --project <original project path>", self.profile)
            }
            Some(Kind::Clean) | None => format!("clean {}", self.profile),
        };
        format!(
            "Profile publication is incomplete. Run: {} {action}",
            self.expected.command_prefix()
        )
    }

    pub(super) fn interrupted_error(&self) -> Failure {
        if self.v2_non_clean_tx()
            && let Err(failure) = self.check_interrupted()
        {
            return failure;
        }
        PublicationIncomplete.err(self.incomplete())
    }

    pub(super) fn validate_protocol(&self) -> Checked<()> {
        let tx = self.transaction.as_ref();
        let bad_ref = [
            self.backup.as_ref(),
            self.retired.as_ref(),
            tx.and_then(|tx| tx.before.as_ref()),
        ]
        .into_iter()
        .flatten()
        .any(|reference| !fs::valid_token(&reference.token));
        let bad_tx = tx.is_some_and(|tx| {
            tx.before
                .as_ref()
                .is_some_and(|reference| reference.token != self.publication)
                || (tx.kind != Kind::Clean && tx.before.is_none())
                || tx
                    .project
                    .as_deref()
                    .is_some_and(|id| !project::valid_id(id))
                || [tx.native.as_ref(), tx.reverse.as_ref()]
                    .into_iter()
                    .flatten()
                    .any(|receipt| !fs::valid_token(&receipt.token))
                || (tx.kind == Kind::Unregister && tx.project.is_none())
                || tx
                    .assets
                    .as_ref()
                    .is_some_and(|token| !self.assets.iter().any(|asset| &asset.token == token))
        });
        let bad_v1 = self.version == VERSION
            && (tx.is_some()
                || self.backup.is_some()
                || self.retired.is_some()
                || !self.bindings.is_empty());
        let bad_v2 = self.version == OWNER_VERSION
            && ((tx.is_some() != (self.state == State::Publishing))
                || self.prior_spec.is_some()
                || self.native_before.is_some());
        if bad_ref || bad_tx || bad_v1 || bad_v2 {
            return Ownership.fail(format!(
                "invalid Profile recovery protocol in ownership record. {RECOVER_OWNER}"
            ));
        }
        Ok(())
    }

    pub(super) fn v2_non_clean_tx(&self) -> bool {
        self.transaction
            .as_ref()
            .is_some_and(|tx| tx.kind != Kind::Clean)
    }

    pub(super) fn check_interrupted(&self) -> Checked<&'static str> {
        let Some(tx) = &self.transaction else {
            return Ok("none");
        };
        if let Some(before) = &tx.before {
            before.read(self)?;
        }
        if tx.kind == Kind::Restore {
            self.backup
                .as_ref()
                .or_fail(RecoveryEvidence, "Interrupted restore target is missing")?
                .read(self)?;
        } else if tx.kind == Kind::Unregister
            && let Some(backup) = &self.backup
        {
            backup.read(self)?;
        }
        Ok(match tx.kind {
            Kind::Clean | Kind::Unregister => "cleaning",
            Kind::Apply | Kind::Restore => "interrupted",
        })
    }

    pub(super) fn check_backup_target(&self) -> Checked<()> {
        if let Some(backup) = &self.backup {
            self.restore_target(backup)?;
        }
        Ok(())
    }

    pub(super) fn preflight_undo(&self, skip_inspect: bool) -> Checked<Option<UndoPlan>> {
        let Some(reference) = self
            .backup
            .as_ref()
            .filter(|_| self.state == State::Published)
        else {
            return Ok(None);
        };
        let target = self.restore_target(reference)?;
        Ok(Some(UndoPlan {
            prepared: self.prepare_restore(&target, skip_inspect)?,
            target,
        }))
    }

    fn restore_target(&self, reference: &SnapshotRef) -> Checked<Snapshot> {
        let mut target = reference.read(self)?;
        RecoveryEvidence.check(
            target.owner.state == State::Published,
            "Profile recovery snapshot has no previous publication.",
        )?;
        target
            .owner
            .merge_bindings(&self.expected.plan, &self.bindings)?;
        Ok(target)
    }

    fn merge_bindings(
        &mut self,
        plan: &Plan,
        extra: &BTreeMap<String, (String, resolve::Account)>,
    ) -> Checked<()> {
        for (id, binding) in plan.owners.iter().chain(extra) {
            match self
                .expected
                .plan
                .owners
                .iter()
                .chain(&self.bindings)
                .find(|(key, _)| key.eq_ignore_ascii_case(id))
            {
                Some((key, saved)) if key == id && saved == binding => {}
                Some(_) => {
                    return NativeBinding.fail(
                        "Pi provider ID already belongs to another binding. Choose a new custom provider ID.",
                    );
                }
                None => {
                    self.bindings.insert(id.clone(), binding.clone());
                }
            }
        }
        if self.state != State::Idle
            && native_conflict(&self.expected.plan, self.bindings.keys()).is_some()
        {
            return NativeBinding.fail("Restoring the native Pi provider would conflict with its delivered explicit binding. Choose a new custom provider ID.");
        }
        Ok(())
    }

    fn register_stage(
        &mut self,
        dir: &Dir,
        output: &Output,
        save: impl FnOnce(&mut Self, Identity),
    ) -> Checked<()> {
        if output.id.is_none() {
            let mut staged = stage(output, &self.publication)?;
            save(self, staged.id);
            staged.remove_on_drop = false;
            self.write(dir, false)?;
        }
        Ok(())
    }

    fn prepare_outputs(&mut self, dir: &Dir, before: &Snapshot) -> Checked<()> {
        let tx = self.tx().clone();
        if let Some(token) = &tx.assets {
            let index = self
                .assets
                .iter()
                .position(|asset| &asset.token == token)
                .expect("registered assets");
            let outputs: Vec<_> = self.assets[index].outputs(&self.expected).collect();
            let mut receipts = Vec::new();
            for (output, token) in &outputs {
                if output.id.is_none() {
                    receipts.push(stage(output, token)?);
                }
            }
            for ((_, file), staged) in self.assets[index]
                .files
                .iter_mut()
                .filter(|(_, file)| file.id.is_none())
                .zip(&mut receipts)
            {
                file.id = Some(staged.id);
                staged.remove_on_drop = false;
            }
            if !receipts.is_empty() {
                self.write(dir, false)?;
            }
        }
        if !tx.omit_overlay
            && let Some(id) = &tx.project
            && let Some(output) = self.expected.overlay_output(id)?
        {
            self.register_stage(dir, &output, |owner, receipt| {
                owner.expected.projects.get_mut(id).unwrap().receipt = Some(receipt)
            })?;
        }
        let [spec, launcher, locator] = self.expected.outputs(self.outputs)?;
        self.register_stage(dir, &spec, |owner, id| owner.outputs.spec = Some(id))?;
        if before.owner.state != State::Published {
            self.register_stage(dir, &launcher, |owner, id| {
                owner.outputs.launcher = Some(id)
            })?;
            self.register_stage(dir, &locator, |owner, id| owner.outputs.locator = Some(id))?;
        }
        Ok(())
    }

    fn ensure_root(&mut self, dir: &Dir) -> Checked<()> {
        if let Some(root) = root_identity(&self.expected.root)? {
            return Ownership.check(Some(root) == self.root_id, ROOT_CONFLICT);
        }
        let parent_dir = create_dir(
            parent(&self.expected.root),
            Ownership,
            "native roots directory",
        )?;
        Ownership.check(
            self.root_id.is_none(),
            "recorded native root disappeared during publication",
        )?;
        let mut staged = Staged::new(
            parent_dir,
            format!(".pryce-{}-root", self.publication),
            Contents::Directory,
        )
        .io_err(OperationFailed, "cannot stage native root")?;
        self.root_id = Some(staged.id);
        staged.remove_on_drop = false;
        self.write(dir, false)?;
        staged
            .publish(&self.expected.root)
            .io_err(OperationFailed, "cannot publish native root")
    }

    fn native_plans(&self, before: &Snapshot) -> (Plan, Plan) {
        (
            without_rows(before.owner.expected.plan.clone(), &before.missing_native),
            without_rows(self.expected.plan.clone(), &self.tx().missing_target),
        )
    }

    fn transfer_native(
        &mut self,
        dir: &Dir,
        before: &Snapshot,
        reverse: bool,
        dry_run: bool,
    ) -> Checked<bool> {
        let (old, new) = self.native_plans(before);
        let root = self.expected.root.clone();
        let forward = self.tx().native.clone();
        let mut delivered = self.tx().delivered;
        let staged_for = |receipt: &Option<NativeReceipt>| {
            receipt
                .as_ref()
                .map(|receipt| receipt.staged(&root))
                .transpose()
        };
        if !delivered && reverse {
            let staged = staged_for(&forward)?;
            delivered = matches!(staged, Some(None));
            if !delivered {
                check_tx_models(&root, &old, &new)?;
                if !dry_run && let Some(Some((model_dir, path))) = staged {
                    self.tx_mut().native = None;
                    self.write(dir, false)?;
                    forward
                        .expect("forward stage receipt")
                        .discard(&model_dir, &path)?;
                }
                return Ok(false);
            }
        }
        let (from, to, receipt) = if reverse {
            (&new, &old, self.tx().reverse.clone())
        } else {
            (&old, &new, forward)
        };
        let staged = if !reverse && delivered {
            Some(None)
        } else {
            staged_for(&receipt)?
        };
        if matches!(staged, Some(None)) {
            check_tx_models(&root, to, from)?;
            if !dry_run && let Some(model_dir) = pi::model_dir(&root)? {
                model_dir
                    .sync()
                    .io_err(NativeModelsFormat, "cannot sync models.json")?;
            }
            return Ok(true);
        }
        if let Some(change) = check_tx_models(&root, from, to)?
            && !dry_run
        {
            let token = fs::token();
            let checksum = fs::fnv64(&change.bytes);
            change.publish(&token, |id| {
                let saved = NativeReceipt {
                    token: token.clone(),
                    id,
                    checksum,
                };
                let tx = self.tx_mut();
                if reverse {
                    tx.delivered = true;
                    tx.reverse = Some(saved);
                } else {
                    tx.native = Some(saved);
                }
                self.write(dir, false)
            })?;
            if let Some(Some((model_dir, path))) = staged {
                receipt
                    .expect("registered receipt")
                    .discard(&model_dir, &path)?;
            }
            if !reverse {
                self.tx_mut().delivered = true;
                self.write(dir, false)?;
            }
        }
        Ok(delivered)
    }

    fn check_retained(
        &self,
        before: &Snapshot,
        reverse: bool,
        report: Option<&mut Report>,
    ) -> Checked<()> {
        let prior = &before.owner;
        if prior.state != State::Published {
            return Ok(());
        }
        Ownership.check(
            root_identity(&self.expected.root)? == prior.root_id,
            ROOT_CONFLICT,
        )?;
        let kept = if reverse { prior } else { self };
        let check = |output: &Output| {
            if output.check().reason(OutputPathUnreadable)? != Found::Matching {
                Err(output.conflict())
            } else {
                Ok(())
            }
        };
        let [_, launcher, locator] = kept.expected.outputs(kept.outputs)?;
        check(&launcher)?;
        check(&locator)?;
        let skip_asset = self.transaction.as_ref().and_then(|tx| tx.assets.as_ref());
        if let Some(asset) = kept.assets.last()
            && (reverse || skip_asset != Some(&asset.token))
        {
            for (output, _) in asset.outputs(&kept.expected) {
                check(&output)?;
            }
        }
        kept.check_registered_overlays(
            self.transaction
                .as_ref()
                .and_then(|tx| tx.project.as_deref()),
            report,
        )
    }

    fn transfer_outputs(
        &self,
        before: &Snapshot,
        reverse: bool,
        dry_run: bool,
        report: Option<&mut Report>,
    ) -> Checked<()> {
        self.check_retained(before, reverse, report)?;
        let tx = self.tx();
        if let Some(token) = &tx.assets {
            let generation = self
                .assets
                .iter()
                .find(|asset| &asset.token == token)
                .expect("registered assets");
            for (output, token) in generation.outputs(&self.expected) {
                output.transfer(None, &token, reverse, dry_run)?;
            }
        }
        if let Some(id) = &tx.project {
            let old = before.previous_overlay(id)?;
            if !tx.omit_overlay
                && let Some(next) = self.expected.overlay_output(id)?
            {
                if reverse && tx.kind == Kind::Restore && old.is_none() && next.id.is_none() {
                    check_absent_overlay(next.path.clone())?;
                }
                next.transfer(old.as_ref(), &self.publication, reverse, dry_run)?;
            } else if let Some(old) = &old {
                let reason = if reverse {
                    ProjectOverlayRestore
                } else {
                    ProjectOverlayConflict
                };
                let error = |e| old.overlay_failure(reason, Some(e));
                let bad = if reverse {
                    old.check().map_err(error)? != Found::Matching
                } else {
                    old.remove(None, &self.publication, dry_run, false)
                        .map_err(error)?
                        .conflict
                        .is_some()
                };
                if bad {
                    return Err(old.overlay_failure(reason, None));
                }
            } else {
                check_absent_overlay(self.expected.project_path(id))?;
            }
        }
        let [spec, launcher, locator] = self.expected.outputs(self.outputs)?;
        if before.owner.state == State::Published {
            let old = before
                .owner
                .expected
                .launch_output(before.owner.outputs.spec)?;
            return spec.transfer(Some(&old), &self.publication, reverse, dry_run);
        }
        for output in [launcher, locator, spec] {
            output.transfer(None, &self.publication, reverse, dry_run)?;
        }
        Ok(())
    }

    fn rollback(
        mut self,
        dir: &Dir,
        before: &Snapshot,
        dry_run: bool,
        auto: bool,
    ) -> Checked<Self> {
        let actual = root_identity(&self.expected.root)?;
        let ok_root = (actual.is_none() || actual == self.root_id)
            && (before.owner.state != State::Published || actual == before.owner.root_id);
        Ownership.check(ok_root, ROOT_CONFLICT)?;
        let staged_root = if actual.is_none() && self.root_id.is_some() {
            let parent_dir = open_dir(
                parent(&self.expected.root),
                false,
                Ownership,
                "native roots directory",
            )?
            .or_fail(Ownership, "recorded staged root is missing")?;
            let staged_path = parent_dir.entry(format!(".pryce-{}-root", self.publication));
            fs::optional(std::fs::symlink_metadata(&staged_path))
                .io_err(Ownership, "staged root")?
                .map(|metadata| {
                    let empty = metadata.is_dir()
                        && std::fs::read_dir(&staged_path)
                            .is_ok_and(|mut entries| entries.next().is_none());
                    Ownership.check(
                        empty && Some(Identity::from(&metadata)) == self.root_id,
                        "staged native root conflicts with Profile ownership",
                    )?;
                    Ok((parent_dir, staged_path))
                })
                .transpose()?
        } else {
            None
        };
        self.transfer_outputs(before, true, true, None)?;
        self.transfer_native(dir, before, true, true)?;
        if dry_run {
            return Ok(self);
        }
        dir.sync()
            .io_err(OperationFailed, "cannot confirm pending Profile ownership")?;
        let delivered = self.transfer_native(dir, before, true, false)?;
        self.transfer_outputs(before, true, false, None)?;
        if let Some((parent_dir, staged_path)) = staged_root
            && root_identity(&self.expected.root)?.is_none()
            && std::fs::symlink_metadata(&staged_path).is_ok_and(|metadata| {
                metadata.is_dir() && Some(Identity::from(&metadata)) == self.root_id
            })
        {
            std::fs::remove_dir(staged_path)
                .and_then(|()| parent_dir.sync())
                .io_err(OperationFailed, "cannot remove staged root")?;
        }
        let mut restored = before.owner.clone();
        restored.version = OWNER_VERSION;
        restored.root_id = actual;
        if auto {
            restored.backup = self.backup;
        }
        if delivered {
            restored.merge_bindings(&self.expected.plan, &self.bindings)?;
        }
        restored.write(dir, false)?;
        Ok(restored)
    }

    fn check_unregistration(&self, id: &str) -> Checked<bool> {
        match &self.backup {
            Some(backup) => Ok(backup.read(self)?.owner.expected.projects.contains_key(id)),
            None => Ok(false),
        }
    }

    fn commit(&mut self, dir: &Dir, before: &Snapshot, invalidate: bool) -> Checked<()> {
        let tx = self.transaction.take().expect("transaction");
        self.retired = tx.before;
        match tx.kind {
            Kind::Apply => {
                self.backup = self
                    .retired
                    .clone()
                    .filter(|_| before.owner.state == State::Published);
                self.bindings
                    .retain(|id, saved| self.expected.plan.owners.get(id) != Some(saved));
            }
            Kind::Restore => self.backup = None,
            Kind::Unregister if invalidate => self.backup = None,
            Kind::Unregister => {}
            Kind::Clean => unreachable!(),
        }
        self.state = State::Published;
        self.native_stage = None;
        self.write(dir, false)
    }

    fn run_forward(mut self, dir: &Dir, before: &Snapshot, report: &mut Report) -> Checked<()> {
        let tx = self.tx().clone();
        let result = (|| {
            let invalidate = tx.kind == Kind::Unregister
                && self.check_unregistration(tx.project.as_deref().unwrap())?;
            self.check_retained(before, false, Some(report))?;
            self.prepare_outputs(dir, before)?;
            self.ensure_root(dir)?;
            if tx.kind != Kind::Unregister {
                self.transfer_native(dir, before, false, false)?;
            }
            self.transfer_outputs(before, false, false, Some(report))?;
            self.commit(dir, before, invalidate)
        })();
        let Err(error) = result else {
            publication(report, tx.kind, before);
            return self.await_cleanup(Some(dir), report);
        };
        let Some(visible) = Self::read(
            dir,
            &self.expected.data_dir,
            &self.profile,
            Some(&self.config_dir),
        )?
        else {
            return Err(error);
        };
        if visible.publication != self.publication {
            return Err(error);
        }
        if visible.state == State::Published {
            publication(report, tx.kind, before);
            report.set("cleanup", "pending");
            return PublicationOther.fail(format!("The Profile version is active, but publication durability could not be confirmed. {}", error.detail));
        }
        let status = match tx.kind {
            Kind::Apply => match visible.rollback(dir, before, false, true) {
                Ok(restored) => match restored.preflight_undo(false) {
                    Ok(Some(_)) => "available",
                    Ok(None) => "none",
                    Err(_) => "unknown",
                },
                Err(recovery_error) => {
                    report.set("recovery", "interrupted");
                    return Err(error.with_detail(|detail| {
                        format!(
                            "{detail}. Recovery remains pending. {}",
                            recovery_error.detail
                        )
                    }));
                }
            },
            Kind::Restore => "interrupted",
            Kind::Unregister | Kind::Clean => "cleaning",
        };
        report.set("recovery", status);
        Err(error)
    }

    pub(super) fn pending_cleanup(&self) -> bool {
        self.retired.is_some() || self.expired_assets().is_some()
    }

    pub(super) fn check_cleanup(&mut self, dir: Option<&Dir>) -> Checked<()> {
        if let Some(retired) = &self.retired {
            let dry_run = dir.is_none();
            if let Some(dir) = dir {
                dir.sync().io_err(
                    OperationFailed,
                    "cannot confirm committed Profile ownership",
                )?;
            }
            let before = retired.read(self)?;
            if before.owner.state == State::Published {
                discard_old_stage(
                    &before
                        .owner
                        .expected
                        .launch_output(before.owner.outputs.spec)?,
                    &retired.token,
                    dry_run,
                )?;
                if let Some(id) = &before.project
                    && let Some(output) = before.previous_overlay(id)?
                {
                    discard_old_stage(&output, &retired.token, dry_run)?;
                }
            }
            if self.backup.as_ref() == Some(retired)
                && let Some(older) = &before.older
            {
                older.prune(self, dry_run)?;
            }
        }
        let remove_expired = self.expired_assets().is_some();
        if let Some(expired) = self.expired_assets() {
            self.prune_asset(expired, dir.is_none())?;
        }
        if let Some(dir) = dir {
            if remove_expired {
                self.assets.remove(0);
            }
            if self.retired.take().is_some() || remove_expired {
                self.write(dir, false)?;
            }
        }
        Ok(())
    }

    pub(super) fn prune_asset(&self, asset: &AssetGeneration, dry_run: bool) -> Checked<()> {
        let (issues, _) = asset.clean(&self.expected, dry_run);
        if !issues.is_empty() {
            return CleanupFailed.fail(format!(
                "expired asset cleanup failed. {}. Move each conflicting entry aside, then retry the same apply.",
                issues.join("\npryce: ")
            ));
        }
        Ok(())
    }

    pub(super) fn await_cleanup(&mut self, dir: Option<&Dir>, report: &mut Report) -> Checked<()> {
        if self.pending_cleanup() {
            report.set("cleanup", "pending");
            self.check_cleanup(dir).map_err(|failure| {
                failure.with_detail(|e| format!("{e} The published Profile version is active."))
            })?;
            if dir.is_some() {
                report.set("cleanup", "cleaned");
            }
        }
        Ok(())
    }

    pub(super) fn check_registered_overlays(
        &self,
        skip: Option<&str>,
        mut report: Option<&mut Report>,
    ) -> Checked<()> {
        for id in self.expected.projects.keys() {
            if skip != Some(id.as_str())
                && let Some(output) = self.expected.overlay_output(id)?
                && let Err(failure) = output.check_overlay()
            {
                if let Some(report) = report.as_deref_mut() {
                    report.set("project_paths", [&output.path]);
                }
                return Err(failure);
            }
        }
        Ok(())
    }

    fn prepare_restore(&self, target: &Snapshot, skip_inspect: bool) -> Checked<Prepared> {
        if !skip_inspect {
            inspect(&self.expected, Some(self))?;
        }
        let mut spec = target.owner.expected.clone();
        let project = restore_project(
            &self.expected,
            &spec,
            target.project.as_deref().filter(|_| target.missing_overlay),
        )?;
        self.check_registered_overlays(None, None)?;
        let omit = target.missing_overlay;
        if let Some(id) = &project
            && !omit
        {
            if self.expected.overlay_output(id)?.is_none()
                && let Some(output) = spec.overlay_output(id)?
            {
                check_absent_overlay(output.path)?;
            }
            if let Some(registration) = spec.projects.get_mut(id) {
                registration.receipt = None;
            }
        }
        self.clone().check_cleanup(None)?;
        let mut reusable = None;
        let mut new_assets = None;
        if let Some(asset) = target.owner.assets.last() {
            let mut missing = false;
            for (output, _) in asset.outputs(&spec) {
                match output.check().reason(RecoveryConflict)? {
                    Found::Matching => {}
                    Found::Absent => missing = true,
                    Found::Replaced => return Err(output.conflict()),
                }
            }
            if missing {
                let mut rebuilt = asset.clone();
                rebuilt.token = fs::token();
                for file in rebuilt.files.values_mut() {
                    file.id = None;
                }
                new_assets = Some(rebuilt);
            } else {
                reusable = Some(&asset.token);
            }
        } else if !self.assets.is_empty() {
            // Explicit empty generation keeps assets from the left version addressable by a running host.
            new_assets = Some(AssetGeneration {
                token: fs::token(),
                files: BTreeMap::new(),
            });
        }
        let missing = pi::absent(&spec.root, &self.expected.plan)?;
        let old = without_rows(self.expected.plan.clone(), &missing);
        let new = without_rows(spec.plan.clone(), &target.missing_native);
        if let Some(change) = pi::diff(&spec.root, &old, &new, false)? {
            check_native_reverse(&change)?;
        }
        let mut prepared = Prepared::new(
            spec,
            Some(self),
            Kind::Restore,
            project,
            new_assets,
            missing,
        )?;
        prepared.next.tx_mut().omit_overlay = omit;
        prepared
            .next
            .tx_mut()
            .missing_target
            .clone_from(&target.missing_native);
        if let Some(token) = reusable {
            let index = prepared
                .next
                .assets
                .iter()
                .position(|asset| &asset.token == token)
                .or_fail(
                    RecoveryEvidence,
                    "Profile recovery asset generation is no longer registered.",
                )?;
            let asset = prepared.next.assets.remove(index);
            prepared.next.assets.push(asset);
        }
        prepared
            .next
            .merge_bindings(&self.expected.plan, &self.bindings)?;
        prepared.check_capacity()?;
        Ok(prepared)
    }

    fn report_target(&self, report: &mut Report, before: &Snapshot, target: &Self) -> Checked<()> {
        let spec = &self.expected;
        let project = self
            .transaction
            .as_ref()
            .and_then(|tx| tx.project.as_deref());
        spec.report_outputs(report, true);
        report.set(
            "recovery_target",
            if target.state == State::Idle {
                "idle"
            } else {
                "previous_publication"
            },
        );
        let path = project.map(|id| spec.project_path(id));
        report.set("project_paths", path.as_slice());
        let (old, new) = self.native_plans(before);
        if pi::rows(&old)? != pi::rows(&new)? {
            let models = spec.root.join("models.json");
            report.set("models_path", &models);
            report.line(format_args!("Managed Pi models file: {models:?}"));
        }
        let (old_assets, new_assets) = (before.owner.assets.last(), self.assets.last());
        if old_assets.map(|asset| &asset.token) != new_assets.map(|asset| &asset.token) {
            let paths: Vec<_> = old_assets
                .into_iter()
                .chain(new_assets)
                .filter(|asset| !asset.files.is_empty())
                .map(|asset| spec.asset_dir(&asset.token))
                .collect();
            for path in &paths {
                report.line(format_args!("Managed asset directory: {path:?}"));
            }
            report.set("asset_paths", paths);
        }
        if target.state == State::Published {
            report.line(format_args!("Target publication: {}", target.publication));
        }
        if let Some(id) = project
            && let Some(project) = [target, &before.owner, self]
                .into_iter()
                .find_map(|owner| owner.expected.projects.get(id))
        {
            report.line(format_args!("Project root: {:?}", project.root));
        }
        if let Some(path) = path {
            report.line(format_args!("Managed overlay path: {path:?}"));
        }
        Ok(())
    }

    fn resume_late(
        mut self,
        dir: &Dir,
        before: &Snapshot,
        native: bool,
        dry_run: bool,
        report: &mut Report,
    ) -> Checked<()> {
        self.transfer_outputs(before, false, true, Some(report))?;
        if native {
            self.transfer_native(dir, before, false, true)?;
        }
        if !dry_run {
            self.run_forward(dir, before, report)?;
        }
        Ok(())
    }

    pub(super) fn unregister(
        mut self,
        dir: &Dir,
        path: &Path,
        dry_run: bool,
        report: &mut Report,
    ) -> Checked<()> {
        let pending = if let Some(tx) = &self.transaction {
            if tx.kind != Kind::Unregister {
                return Err(self.interrupted_error());
            }
            self.check_interrupted()?;
            Some(tx.before.as_ref().expect("recorded before").read(&self)?)
        } else if self.state == State::Publishing {
            return Err(self.interrupted_error());
        } else {
            None
        };
        let prior = pending.as_ref().map_or(&self, |before| &before.owner);
        let root = prior
            .expected
            .projects
            .values()
            .find(|project| project.root == path)
            .map_or_else(
                || project::canonical(path, true).reason(ProjectInvalidPath),
                |project| Ok(project.root.clone()),
            )?;
        let id = project::id(&root);
        if pending
            .as_ref()
            .is_some_and(|before| before.project.as_deref() != Some(&id))
        {
            return Err(self.interrupted_error());
        }
        prior.expected.check_project_id(&id, &root)?;
        if !prior.expected.projects.contains_key(&id) {
            report.line(format_args!("No registration at project root {root:?}."));
            return Ok(());
        }
        let revoke = self.check_unregistration(&id)?;
        report.set("project_paths", [prior.expected.project_path(&id)]);
        if let Some(before) = pending.as_ref()
            && self.outputs.spec.is_some()
        {
            self.resume_late(dir, before, false, dry_run, report)?;
        } else {
            let early = pending
                .map(|before| -> Checked<_> {
                    self.transfer_outputs(&before, true, true, Some(report))?;
                    let base = before.staging_base(&self);
                    Ok((std::mem::replace(&mut self, base), before))
                })
                .transpose()?;
            inspect(&self.expected, Some(&self))?;
            self.check_registered_overlays(Some(&id), Some(report))?;
            let mut spec = self.expected.clone();
            spec.projects.remove(&id);
            let prepared = Prepared::new(
                spec,
                Some(&self),
                Kind::Unregister,
                Some(id),
                None,
                Vec::new(),
            )?;
            prepared.check_capacity()?;
            self.await_cleanup((!dry_run && early.is_none()).then_some(dir), report)?;
            finish_early(
                dir,
                early.as_ref().map(|(owner, before)| (owner, before)),
                prepared,
                dry_run,
                report,
            )?;
        }
        if dry_run {
            report.set("publication", "would_publish");
            if revoke {
                report.set("recovery", "would_revoke");
                report.line("Would revoke recovery eligibility.");
            }
        }
        report.line(format_args!(
            "{} project {root:?}.",
            if dry_run {
                "Would unregister"
            } else {
                "Unregistered"
            }
        ));
        Ok(())
    }

    pub(super) fn clean_intent(&mut self, dir: &Dir, dry_run: bool) -> Checked<()> {
        if let Some(tx) = &self.transaction {
            return if tx.kind == Kind::Clean {
                if !dry_run {
                    dir.sync()
                        .io_err(OperationFailed, "cannot confirm Profile clean intent")?;
                }
                self.check_cleanup((!dry_run).then_some(dir))
            } else {
                if self.v2_non_clean_tx() {
                    self.check_interrupted()?;
                }
                PublicationIncomplete.fail(
                    "Another Profile operation is incomplete. Recover it or retry the recorded project cleanup before cleaning the Profile.",
                )
            };
        }
        if dry_run || (self.version == VERSION && self.state == State::Publishing) {
            return self.check_cleanup(None);
        }
        self.check_cleanup(None)?;
        if self.native_stage.is_some() {
            self.expected.plan = self.native_plan()?.clone();
            self.native_before = None;
            self.native_stage = None;
        }
        self.version = OWNER_VERSION;
        self.state = State::Publishing;
        self.backup = None;
        self.transaction = Some(Transaction {
            kind: Kind::Clean,
            ..Transaction::default()
        });
        self.write(dir, false)?;
        self.check_cleanup(Some(dir))
    }

    pub(super) fn reconcile_legacy(&mut self, dir: &Dir) -> Checked<()> {
        let (Some(receipt), Some(old)) = (self.native_stage, self.native_before.as_ref()) else {
            return Ok(());
        };
        let active = self.native_plan()?.clone();
        let root = &self.expected.root;
        let discard = if let Some((model_dir, path)) = pi::staged(root, &self.publication, receipt)?
            && let Some(change) = pi::diff(root, old, &self.expected.plan, true)?
            && fs::read(&path).is_ok_and(|bytes| bytes.as_deref() == Some(&change.bytes))
        {
            Some((model_dir, path))
        } else {
            None
        };
        self.expected.plan = active;
        self.native_before = None;
        self.native_stage = None;
        self.write(dir, false)?;
        if let Some((model_dir, path)) = discard
            && pi::model_identity(&path)? == Some(receipt)
        {
            model_dir
                .remove_file(&path)
                .io_err(NativeModelsFormat, "cannot remove staged models.json")?;
        }
        Ok(())
    }
}

pub(super) fn restore(config: &Path, command: &Command, report: &mut Report) -> Checked<()> {
    let data = config::clean_data(config)?;
    let unavailable =
        "No Profile recovery target is available. Apply a change before requesting a rollback.";
    let (dir, mut owner) = locked_owner(config, &data, &command.name, !command.dry_run)?
        .or_fail(NoRecoveryTarget, unavailable)?;
    let pending = owner.transaction.as_ref();
    if pending.is_some_and(|tx| matches!(tx.kind, Kind::Clean | Kind::Unregister))
        || (owner.state == State::Publishing && pending.is_none())
    {
        return Err(owner.interrupted_error());
    }
    if let Some(tx) = pending {
        let before = tx.before.as_ref().expect("recorded before").read(&owner)?;
        report.set("recovery", "interrupted");
        if tx.kind == Kind::Apply {
            owner.report_target(report, &before, &before.owner)?;
            owner.rollback(&dir, &before, command.dry_run, false)?;
            report.line(if command.dry_run {
                "Would recover the interrupted publication."
            } else {
                "Recovered the interrupted publication."
            });
            if !command.dry_run {
                report.set("recovery", "none");
            }
            return Ok(());
        }
        let backup = owner
            .backup
            .as_ref()
            .or_fail(RecoveryEvidence, "Interrupted restore target is missing")?
            .read(&owner)?;
        if owner.outputs.spec.is_none() {
            // No live transfer is authorized before staging the spec.
            owner.transfer_outputs(&before, true, true, Some(report))?;
            if pi::absent(&owner.expected.root, &before.owner.expected.plan)?
                != before.missing_native
            {
                return Err(tx_native_error(NativeMissingRow.err("")));
            }
            let (old, new) = owner.native_plans(&before);
            check_tx_models(&owner.expected.root, &old, &new)?;
            let prepared = before
                .staging_base(&owner)
                .prepare_restore(&backup, false)
                .map_err(tx_native_error)?;
            prepared
                .next
                .report_target(report, &prepared.before, &backup.owner)?;
            finish_early(
                &dir,
                Some((&owner, &before)),
                prepared,
                command.dry_run,
                report,
            )?;
        } else {
            owner.report_target(report, &before, &backup.owner)?;
            owner.resume_late(&dir, &before, true, command.dry_run, report)?;
        }
        report.line(if command.dry_run {
            "Would resume the interrupted restore."
        } else {
            "Restored the previous publication."
        });
        return Ok(());
    }
    if owner.backup.is_none() || owner.state != State::Published {
        report.set("recovery", "none");
        return NoRecoveryTarget.fail(unavailable);
    }
    if owner.pending_cleanup() {
        report.set("cleanup", "pending");
    }
    let undo = owner
        .preflight_undo(false)?
        .expect("published owner with backup");
    undo.prepared
        .next
        .report_target(report, &undo.prepared.before, &undo.target.owner)?;
    report.set("recovery", "available");
    if command.dry_run {
        report.set("publication", "would_publish");
        report.line("Would restore the previous publication.");
    } else {
        owner.await_cleanup(Some(&dir), report)?;
        undo.prepared.execute(&dir, false, report)?;
        report.line("Restored the previous publication.");
    }
    Ok(())
}
