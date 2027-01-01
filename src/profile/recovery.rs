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
}

fn bounded(bytes: Vec<u8>, label: &str, reason: Reason) -> Checked<Vec<u8>> {
    if bytes.len() as u64 > fs::FILE_LIMIT {
        return Err(reason.err(format!(
            "capacity error: {label} would exceed 256 KiB. Select fewer or smaller assets or project inputs."
        )));
    }
    Ok(bytes)
}

pub(super) fn owner_bytes(owner: &Owner) -> Checked<Vec<u8>> {
    let bytes = if owner.version == VERSION {
        json(owner).map_err(|e| Reason::OperationFailed.err(e))?
    } else {
        serde_json::to_vec(owner)
            .map_err(|_| Reason::OperationFailed.err("cannot encode Profile ownership record"))?
    };
    bounded(bytes, "Profile ownership record", Reason::CapacityExceeded)
}

fn snapshot_path(spec: &Spec, token: &str, local: bool) -> PathBuf {
    if local {
        return owner_dir(&spec.data_dir, &spec.profile).join(format!(".before-{token}.json"));
    }
    spec.data_dir
        .join("compiled/backups/last")
        .join(&spec.profile)
        .join(format!("{token}.json"))
}

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |value, byte| {
        (value ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

impl SnapshotRef {
    fn contents(&self, dir: &Dir, path: &Path, reason: Reason) -> Checked<Option<Vec<u8>>> {
        let path = entry(dir, path);
        let invalid = "Profile recovery snapshot changed or conflicts with its ownership record.";
        let identity = || fs::file_identity(&path).map_err(|e| reason.io(SNAPSHOT, e));
        match identity()? {
            None => return Ok(None),
            Some(id) if id == self.id => {}
            _ => return Err(reason.err(invalid)),
        }
        let bytes = fs::read(&path)
            .map_err(|e| reason.io(SNAPSHOT, e))?
            .filter(|bytes| checksum(bytes) == self.checksum)
            .ok_or_else(|| reason.err(invalid))?;
        if identity()? != Some(self.id) {
            return Err(reason.err(invalid));
        }
        Ok(Some(bytes))
    }

    fn path(&self, owner: &Owner) -> PathBuf {
        snapshot_path(&owner.expected, &self.token, self.local)
    }

    fn read(&self, owner: &Owner) -> Checked<Snapshot> {
        let path = self.path(owner);
        let invalid =
            "Profile recovery snapshot is missing or conflicts with its ownership record.";
        let dir = open_dir(parent(&path), false, SNAPSHOT)
            .map_err(|e| Reason::RecoveryEvidence.err(e))?
            .ok_or_else(|| Reason::RecoveryEvidence.err(invalid))?;
        let bytes = self
            .contents(&dir, &path, Reason::RecoveryEvidence)?
            .ok_or_else(|| Reason::RecoveryEvidence.err(invalid))?;
        let snapshot: Snapshot =
            serde_json::from_slice(&bytes).map_err(|_| Reason::RecoveryEvidence.err(invalid))?;
        let prior = &snapshot.owner;
        prior
            .validate(
                &owner.expected.data_dir,
                &owner.profile,
                Some(&owner.config_dir),
            )
            .map_err(|failure| Reason::RecoveryEvidence.err(failure.detail))?;
        if snapshot.token != self.token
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
                .any(|id| !prior.expected.plan.owners.contains_key(id))
        {
            return Err(Reason::RecoveryEvidence.err(invalid));
        }
        Ok(snapshot)
    }

    fn prune(&self, owner: &Owner, dry_run: bool) -> Checked<()> {
        let path = self.path(owner);
        let Some(dir) =
            open_dir(parent(&path), false, SNAPSHOT).map_err(|e| Reason::CleanupFailed.err(e))?
        else {
            return Ok(());
        };
        if self.contents(&dir, &path, Reason::CleanupFailed)?.is_some() && !dry_run {
            std::fs::remove_file(entry(&dir, &path))
                .and_then(|()| dir.sync())
                .map_err(|e| Reason::CleanupFailed.io(SNAPSHOT, e))?;
        }
        Ok(())
    }
}

impl Owner {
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
        Reason::PublicationIncomplete.err(self.incomplete())
    }

    pub(super) fn validate_protocol(&self) -> Checked<()> {
        let transaction = self.transaction.as_ref();
        let refs = [
            self.backup.as_ref(),
            self.retired.as_ref(),
            transaction.and_then(|tx| tx.before.as_ref()),
        ];
        let invalid = refs
            .into_iter()
            .flatten()
            .any(|r| !fs::valid_token(&r.token));
        let bad_transaction = transaction.is_some_and(|tx| {
            tx.before
                .as_ref()
                .is_some_and(|r| r.token != self.publication)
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
                || tx.assets.as_ref().is_some_and(|token| {
                    !self
                        .assets
                        .iter()
                        .any(|generation| &generation.token == token)
                })
        });
        if invalid
            || bad_transaction
            || (self.version == VERSION
                && (transaction.is_some()
                    || self.backup.is_some()
                    || self.retired.is_some()
                    || !self.bindings.is_empty()))
            || (self.version == OWNER_VERSION
                && ((transaction.is_some() != (self.state == State::Publishing))
                    || self.prior_spec.is_some()
                    || self.native_before.is_some()))
        {
            return Err(Reason::Ownership.err(format!(
                "invalid Profile recovery protocol in ownership record. {RECOVER_OWNER}"
            )));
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
                .ok_or_else(|| {
                    Reason::RecoveryEvidence.err("Interrupted restore target is missing")
                })?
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
            restore_target(self, backup)?;
        }
        Ok(())
    }
}

pub(super) struct UndoPlan {
    target: Snapshot,
    prepared: Prepared,
}

pub(super) fn preflight_undo(owner: &Owner, skip_inspect: bool) -> Checked<Option<UndoPlan>> {
    if owner.state != State::Published {
        return Ok(None);
    }
    let Some(reference) = &owner.backup else {
        return Ok(None);
    };
    let target = restore_target(owner, reference)?;
    let prepared = prepare_restore(owner, &target, skip_inspect)?;
    Ok(Some(UndoPlan { target, prepared }))
}

fn restore_target(owner: &Owner, reference: &SnapshotRef) -> Checked<Snapshot> {
    let mut target = reference.read(owner)?;
    if target.owner.state != State::Published {
        return Err(
            Reason::RecoveryEvidence.err("Profile recovery snapshot has no previous publication.")
        );
    }
    merge_bindings(&mut target.owner, &owner.expected.plan, &owner.bindings)?;
    Ok(target)
}

fn without_rows(mut plan: Plan, absent: &[String]) -> Plan {
    plan.models.retain(|(_, model)| {
        plan.accounts
            .get(&model.account)
            .is_none_or(|account| !absent.contains(&account.provider))
    });
    plan
}

fn native_conflict<'a, I>(plan: &'a Plan, ids: I) -> Option<&'a str>
where
    I: Iterator<Item = &'a String> + Clone,
{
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
        return Err(Reason::NativeBinding.err(format!(
            "Pi provider ID {provider} is needed by the previous native publication. Choose a new custom provider ID."
        )));
    }
    Ok(())
}

fn merge_bindings(
    owner: &mut Owner,
    plan: &Plan,
    extra: &BTreeMap<String, (String, resolve::Account)>,
) -> Checked<()> {
    for (id, binding) in plan.owners.iter().chain(extra) {
        let claim = owner
            .expected
            .plan
            .owners
            .iter()
            .chain(&owner.bindings)
            .find(|(key, _)| key.eq_ignore_ascii_case(id));
        match claim {
            Some((key, saved)) if key == id && saved == binding => {}
            Some(_) => {
                return Err(Reason::NativeBinding.err(
                    "Pi provider ID already belongs to another binding. Choose a new custom provider ID.",
                ));
            }
            None => {
                owner.bindings.insert(id.clone(), binding.clone());
            }
        }
    }
    if owner.state != State::Idle
        && native_conflict(&owner.expected.plan, owner.bindings.keys()).is_some()
    {
        return Err(Reason::NativeBinding.err(
            "Restoring the native Pi provider would conflict with its delivered explicit binding. Choose a new custom provider ID.",
        ));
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
                .map_err(|failure| failure.with_detail(|error| desired.spec.native_error(error)))?;
        }
        let missing = pi::absent(&desired.spec.root, &desired.before)?;
        let prepared = Self::new(
            desired.spec.clone(),
            previous,
            Kind::Apply,
            desired.project.clone(),
            desired.assets.clone(),
            missing,
            Vec::new(),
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
        missing_target: Vec<String>,
    ) -> Checked<Self> {
        if let Some(generation) = &asset {
            spec.validate_assets(generation, kind == Kind::Apply)?;
            for (output, _) in generation.outputs(&spec) {
                if output
                    .check()
                    .map_err(|e| Reason::OutputPathUnreadable.err(e))?
                    != Found::Absent
                {
                    return Err(Reason::OccupiedOutput.err(format!(
                        "compiled asset target at {:?} is occupied. Move the conflicting entry aside and retry the operation.",
                        output.path
                    )));
                }
            }
        }
        let token = fs::token();
        let snap = snapshot_path(&spec, &token, kind == Kind::Unregister);
        open_dir(parent(&snap), false, SNAPSHOT)
            .map_err(|e| Reason::OutputPathUnreadable.err(e))?;
        let mut prior = previous.cloned().unwrap_or_else(|| Owner {
            version: OWNER_VERSION,
            config_dir: spec.config_dir.clone(),
            profile: spec.profile.clone(),
            host: spec.host.clone(),
            state: State::Idle,
            expected: spec.clone(),
            outputs: OutputIds::default(),
            root_id: None,
            publication: token.clone(),
            prior_spec: None,
            native_before: None,
            native_stage: None,
            assets: Vec::new(),
            backup: None,
            retired: None,
            transaction: None,
            bindings: BTreeMap::new(),
        });
        if prior.state == State::Idle {
            let plan = match previous {
                Some(owner) => owner.native_plan()?.clone(),
                None => Plan::default(),
            };
            prior.expected = spec.clone();
            prior.expected.plan = plan;
            prior.expected.projects.clear();
            prior.expected.generation = None;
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
        let bytes = bounded(
            serde_json::to_vec(&before).map_err(|_| {
                Reason::OperationFailed.err("cannot encode Profile recovery snapshot")
            })?,
            SNAPSHOT,
            Reason::CapacityExceeded,
        )?;
        let mut next = prior;
        next.version = OWNER_VERSION;
        next.state = State::Publishing;
        next.expected = spec;
        next.publication = token.clone();
        next.outputs.spec = None;
        if before.owner.state == State::Idle {
            let root = root_identity(&next.expected.root)?;
            if root.is_some() && root != next.root_id {
                return Err(Reason::Ownership.err("native root conflicts with Profile ownership"));
            }
            next.root_id = root;
        }
        next.backup = backup;
        next.transaction = Some(Transaction {
            kind,
            before: Some(SnapshotRef {
                token,
                id: Identity::MAX,
                checksum: u64::MAX,
                local: kind == Kind::Unregister,
            }),
            project,
            assets: asset.as_ref().map(|generation| generation.token.clone()),
            missing_target,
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
        let tx = worst.transaction.as_mut().expect("transaction");
        worst.root_id = Some(Identity::MAX);
        worst.outputs = OutputIds {
            spec: Some(Identity::MAX),
            launcher: Some(Identity::MAX),
            locator: Some(Identity::MAX),
        };
        let receipt = NativeReceipt {
            token: format!("{}-{}", u32::MAX, u128::MAX),
            id: Identity::MAX,
            checksum: u64::MAX,
        };
        tx.native = Some(receipt.clone());
        tx.reverse = Some(receipt);
        if let Some(id) = &tx.project
            && let Some(project) = worst.expected.projects.get_mut(id)
        {
            project.receipt = Some(Identity::MAX);
        }
        if let Some(token) = &tx.assets
            && let Some(asset) = worst.assets.iter_mut().find(|asset| &asset.token == token)
        {
            for file in asset.files.values_mut() {
                file.id = Some(Identity::MAX);
            }
        }
        check_outputs(&worst.expected)?;
        owner_bytes(&worst)?;
        let mut reverse = self.before.owner.clone();
        reverse.version = OWNER_VERSION;
        reverse.backup.clone_from(&worst.backup);
        reverse.root_id = Some(Identity::MAX);
        merge_bindings(&mut reverse, &worst.expected.plan, &worst.bindings)?;
        owner_bytes(&reverse).map(|_| ())
    }

    pub(super) fn execute(mut self, dir: &Dir, is_new: bool, report: &mut Report) -> Checked<()> {
        let tx = self.next.transaction.as_mut().expect("transaction");
        let local = tx.kind == Kind::Unregister;
        let path = snapshot_path(&self.next.expected, &self.next.publication, local);
        let backup_dir = open_dir(parent(&path), true, SNAPSHOT)
            .map_err(|e| Reason::OperationFailed.err(e))?
            .expect("created backup directory");
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("valid snapshot name");
        fs::write_atomic(&backup_dir, name, &self.bytes, true)
            .map_err(|e| Reason::OperationFailed.io(SNAPSHOT, e))?;
        let id = fs::file_identity(&entry(&backup_dir, &path))
            .map_err(|e| Reason::OperationFailed.io(SNAPSHOT, e))?
            .ok_or_else(|| Reason::RecoveryEvidence.err("Profile recovery snapshot is missing"))?;
        tx.before = Some(SnapshotRef {
            token: self.next.publication.clone(),
            id,
            checksum: checksum(&self.bytes),
            local,
        });
        self.next.write(dir, is_new)?;
        run_forward(dir, self.next, &self.before, report)
    }
}

fn check_outputs(spec: &Spec) -> Checked<()> {
    let check = |label, bytes: Result<Vec<u8>>| -> Checked<()> {
        let bytes = bytes.map_err(|e| Reason::OperationFailed.err(e))?;
        bounded(bytes, label, Reason::CapacityExceeded).map(|_| ())
    };
    check("Launch spec", json(spec))?;
    for project in spec.projects.values() {
        check("Project overlay", json(&project.overlay))?;
    }
    Ok(())
}

impl Output {
    fn conflict(&self) -> Failure {
        self.conflict_for(Reason::ProjectOverlayRestore)
    }

    fn conflict_for(&self, overlay_reason: Reason) -> Failure {
        if self.label == "project overlay" {
            self.overlay_failure(overlay_reason, None)
        } else {
            Reason::RecoveryConflict.err(format!("{CONFLICT} {} at {:?}.", self.label, self.path))
        }
    }

    fn transfer(
        &self,
        old: Option<&Self>,
        token: &str,
        reverse: bool,
        dry_run: bool,
    ) -> Checked<()> {
        // No live rename was authorized before the receipt. An unregistered
        // staging entry has no ownership proof and is left untouched.
        if reverse && self.id.is_none() {
            return match old {
                Some(old)
                    if old
                        .check()
                        .map_err(|e| Reason::OutputPathUnreadable.err(e))?
                        != Found::Matching =>
                {
                    Err(old.conflict())
                }
                _ => Ok(()),
            };
        }
        let Some(dir) = open_dir(parent(&self.path), false, self.label)
            .map_err(|e| Reason::OutputPathUnreadable.err(e))?
        else {
            return if (reverse || dry_run && self.id.is_none()) && old.is_none() {
                Ok(())
            } else {
                Err(self.conflict())
            };
        };
        let path = entry(&dir, &self.path);
        let stage = dir.entry(self.stage_name(token));
        let check = |output: &Self, path: &Path| {
            output
                .check_at(path, false)
                .map_err(|e| Reason::OutputPathUnreadable.io(output.label, e))
        };
        let new = check(self, &path)?;
        let staged = check(self, &stage)?;
        let live_old = old.map(|output| check(output, &path)).transpose()?;
        let staged_old = old.map(|output| check(output, &stage)).transpose()?;
        let mutate = |operation: &dyn Fn() -> io::Result<()>| {
            if dry_run {
                return Ok(());
            }
            operation()
                .and_then(|()| dir.sync())
                .map_err(|e| Reason::OperationFailed.io(self.label, e))
        };
        let remove_stage = || {
            if self.check_at(&stage, false)? != Found::Matching {
                return Err(io::Error::other(self.conflict().detail));
            }
            std::fs::remove_file(&stage)
        };
        let exchange = || fs::exchange(&stage, &path);
        use Found::{Absent, Matching, Replaced};
        match (reverse, new, staged, live_old, staged_old) {
            (false, Matching, Absent, None, None)
            | (false, Matching, Replaced, _, Some(Matching)) => mutate(&|| Ok(())),
            (false, Absent, Absent, None, None) | (false, Replaced, Absent, Some(Matching), _)
                if dry_run && self.id.is_none() =>
            {
                Ok(())
            }
            (false, Absent, Matching, None, None) => mutate(&|| fs::publish_file(&stage, &path)),
            (false, Replaced, Matching, Some(Matching), _) => mutate(&exchange),
            (true, Matching, Absent, None, None) => mutate(&|| std::fs::remove_file(&path)),
            (true, Matching, Replaced, _, Some(Matching)) => {
                mutate(&exchange)?;
                mutate(&remove_stage)
            }
            (true, Absent, Absent, None, None) | (true, Replaced, Absent, Some(Matching), _) => {
                mutate(&|| Ok(()))
            }
            (true, Absent, Matching, None, None)
            | (true, Replaced, Matching, Some(Matching), _) => mutate(&remove_stage),
            (_, Replaced, s @ (Absent | Matching), None, None)
                if s == Matching || reverse || self.id.is_none() =>
            {
                Err(self.conflict_for(Reason::ProjectOverlayAbsent))
            }
            _ => Err(self.conflict()),
        }
    }
}

fn check_native_reverse(change: &pi::ModelChange) -> Checked<()> {
    let mut file: serde_json::Map<String, serde_json::Value> = match change.original.as_deref() {
        Some(bytes) if !bytes.iter().all(u8::is_ascii_whitespace) => serde_json::from_slice(bytes)
            .map_err(|_| Reason::NativeModelsFormat.err("invalid models.json"))?,
        _ => Default::default(),
    };
    file.entry("providers")
        .or_insert_with(|| serde_json::json!({}));
    let bytes = serde_json::to_vec_pretty(&file)
        .map_err(|_| Reason::NativeModelsFormat.err("cannot encode Pi models.json"))?;
    bounded(bytes, "Reverse models.json", Reason::NativeCapacity).map(|_| ())
}

fn register_stage(
    dir: &Dir,
    owner: &mut Owner,
    output: &Output,
    save: impl FnOnce(&mut Owner, Identity),
) -> Checked<()> {
    if output.id.is_none() {
        let mut staged = stage(output, &owner.publication)?;
        save(owner, staged.id);
        staged.remove_on_drop = false;
        owner.write(dir, false)?;
    }
    Ok(())
}

fn previous_overlay(before: &Snapshot, id: &str) -> Checked<Option<Output>> {
    if before.missing_overlay && before.project.as_deref() == Some(id) {
        return Ok(None);
    }
    before.owner.expected.overlay_output(id)
}

fn prepare_outputs(dir: &Dir, owner: &mut Owner, before: &Snapshot) -> Checked<()> {
    let tx = owner.transaction.clone().expect("transaction");
    if let Some(token) = &tx.assets {
        let index = owner
            .assets
            .iter()
            .position(|asset| &asset.token == token)
            .expect("registered assets");
        let outputs: Vec<_> = owner.assets[index].outputs(&owner.expected).collect();
        let mut receipt = Vec::new();
        for (output, token) in &outputs {
            if output.id.is_none() {
                let staged = stage(output, token)?;
                receipt.push(staged);
            }
        }
        for ((_, file), staged) in owner.assets[index]
            .files
            .iter_mut()
            .filter(|(_, file)| file.id.is_none())
            .zip(&mut receipt)
        {
            file.id = Some(staged.id);
            staged.remove_on_drop = false;
        }
        if !receipt.is_empty() {
            owner.write(dir, false)?;
        }
    }
    if !tx.omit_overlay
        && let Some(id) = &tx.project
        && let Some(output) = owner.expected.overlay_output(id)?
    {
        register_stage(dir, owner, &output, |owner, receipt| {
            owner
                .expected
                .projects
                .get_mut(id)
                .expect("indexed overlay")
                .receipt = Some(receipt);
        })?;
    }
    let [spec, launcher, locator] = owner.expected.outputs(owner.outputs)?;
    register_stage(dir, owner, &spec, |owner, id| owner.outputs.spec = Some(id))?;
    if before.owner.state != State::Published {
        register_stage(dir, owner, &launcher, |owner, id| {
            owner.outputs.launcher = Some(id)
        })?;
        register_stage(dir, owner, &locator, |owner, id| {
            owner.outputs.locator = Some(id)
        })?;
    }
    Ok(())
}

fn ensure_root(dir: &Dir, owner: &mut Owner) -> Checked<()> {
    let root = root_identity(&owner.expected.root)?;
    if root.is_some() {
        return if root == owner.root_id {
            Ok(())
        } else {
            Err(Reason::Ownership.err("native root conflicts with Profile ownership"))
        };
    }
    let name = format!(".pryce-{}-root", owner.publication);
    let parent = open_dir(parent(&owner.expected.root), true, "native roots directory")
        .map_err(|e| Reason::Ownership.err(e))?
        .expect("created native roots directory");
    if owner.root_id.is_some() {
        return Err(Reason::Ownership.err("recorded native root disappeared during publication"));
    }
    let mut staged = Staged::new(parent, name, Contents::Directory)
        .map_err(|e| Reason::OperationFailed.io("cannot stage native root", e))?;
    owner.root_id = Some(staged.id);
    staged.remove_on_drop = false;
    owner.write(dir, false)?;
    staged
        .publish(&owner.expected.root)
        .map_err(|e| Reason::OperationFailed.io("cannot publish native root", e))
}

fn native_plans(owner: &Owner, before: &Snapshot) -> (Plan, Plan) {
    let tx = owner.transaction.as_ref().expect("transaction");
    (
        without_rows(before.owner.expected.plan.clone(), &before.missing_native),
        without_rows(owner.expected.plan.clone(), &tx.missing_target),
    )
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
                .is_ok_and(|bytes| bytes.is_some_and(|bytes| checksum(&bytes) == self.checksum))
            || pi::model_identity(path)? != Some(self.id)
        {
            return Err(Reason::NativeReceipt.err(
                "staged models.json changed. Preserve it and resolve its contents before retrying.",
            ));
        }
        Ok(())
    }

    fn discard(&self, dir: &Dir, path: &Path) -> Checked<()> {
        self.verify(path)?;
        std::fs::remove_file(path)
            .and_then(|()| dir.sync())
            .map_err(|e| Reason::NativeModelsFormat.io("cannot remove staged models.json", e))
    }
}

fn tx_native_error(failure: Failure) -> Failure {
    if matches!(
        failure.reason,
        Reason::NativeMissingRow | Reason::NativeEditedRow
    ) {
        Reason::NativeReceipt.err(
            "models.json changed during an interrupted Profile transaction. Preserve models.json and any staged Pi model files, restore the expected managed rows before retrying recovery, or use a separate Profile.",
        )
    } else {
        failure
    }
}

fn check_tx_models(root: &Path, from: &Plan, to: &Plan) -> Checked<Option<pi::ModelChange>> {
    pi::compare_models(root, from, to, false).map_err(tx_native_error)
}

fn transfer_native(
    dir: &Dir,
    owner: &mut Owner,
    before: &Snapshot,
    reverse: bool,
    dry_run: bool,
) -> Checked<bool> {
    let (old, new) = native_plans(owner, before);
    let tx = owner.transaction.as_ref().expect("transaction");
    let root = &owner.expected.root;
    let forward = tx.native.clone();
    let mut delivered = tx.delivered;
    if !delivered && reverse {
        let staged = forward
            .as_ref()
            .map(|receipt| receipt.staged(root))
            .transpose()?;
        delivered = matches!(staged, Some(None));
        if !delivered {
            check_tx_models(root, &old, &new)?;
            if !dry_run && let Some(Some((models, path))) = staged {
                owner.transaction.as_mut().expect("transaction").native = None;
                owner.write(dir, false)?;
                forward
                    .expect("forward stage receipt")
                    .discard(&models, &path)?;
            }
            return Ok(false);
        }
    }
    let (from, to, receipt) = if reverse {
        (&new, &old, tx.reverse.clone())
    } else {
        (&old, &new, forward)
    };
    let staged = if !reverse && delivered {
        Some(None)
    } else {
        receipt
            .as_ref()
            .map(|receipt| receipt.staged(root))
            .transpose()?
    };
    if matches!(staged, Some(None)) {
        check_tx_models(root, to, from)?;
        if !dry_run && let Some(models) = pi::model_dir(root)? {
            models
                .sync()
                .map_err(|e| Reason::NativeModelsFormat.io("cannot sync models.json", e))?;
        }
        return Ok(true);
    }
    let change = check_tx_models(root, from, to)?;
    if let Some(change) = change
        && !dry_run
    {
        let token = fs::token();
        let checksum = checksum(&change.bytes);
        change.publish(&token, |id| {
            let tx = owner.transaction.as_mut().expect("transaction");
            let saved = NativeReceipt {
                token: token.clone(),
                id,
                checksum,
            };
            if reverse {
                tx.delivered = true;
                tx.reverse = Some(saved);
            } else {
                tx.native = Some(saved);
            }
            owner.write(dir, false)
        })?;
        if let Some(Some((models, path))) = staged {
            receipt
                .expect("registered receipt")
                .discard(&models, &path)?;
        }
        if !reverse {
            owner.transaction.as_mut().expect("transaction").delivered = true;
            owner.write(dir, false)?;
        }
    }
    Ok(delivered)
}

fn check_absent_overlay(path: PathBuf) -> Checked<()> {
    let output = Output {
        label: "project overlay",
        path,
        expected: Expected::File(Vec::new()),
        id: None,
    };
    output.check_overlay().map(|_| ())
}

fn check_retained(
    owner: &Owner,
    before: &Snapshot,
    reverse: bool,
    report: Option<&mut Report>,
) -> Checked<()> {
    let prior = &before.owner;
    if prior.state != State::Published {
        return Ok(());
    }
    if root_identity(&owner.expected.root)? != prior.root_id {
        return Err(Reason::Ownership.err("native root conflicts with Profile ownership"));
    }
    let kept = if reverse { prior } else { owner };
    let check = |output: &Output| {
        if output
            .check()
            .map_err(|e| Reason::OutputPathUnreadable.err(e))?
            != Found::Matching
        {
            return Err(output.conflict());
        }
        Ok(())
    };
    let [_, launcher, locator] = kept.expected.outputs(kept.outputs)?;
    check(&launcher)?;
    check(&locator)?;
    let skip_asset = owner.transaction.as_ref().and_then(|tx| tx.assets.as_ref());
    if let Some(asset) = kept.assets.last()
        && (reverse || skip_asset != Some(&asset.token))
    {
        for (output, _) in asset.outputs(&kept.expected) {
            check(&output)?;
        }
    }
    let skip = owner
        .transaction
        .as_ref()
        .and_then(|tx| tx.project.as_deref());
    check_registered_overlays(kept, skip, report)
}

fn transfer_outputs(
    owner: &Owner,
    before: &Snapshot,
    reverse: bool,
    dry_run: bool,
    report: Option<&mut Report>,
) -> Checked<()> {
    check_retained(owner, before, reverse, report)?;
    let tx = owner.transaction.as_ref().expect("transaction");
    if let Some(token) = &tx.assets {
        let generation = owner
            .assets
            .iter()
            .find(|asset| &asset.token == token)
            .expect("registered assets");
        for (output, token) in generation.outputs(&owner.expected) {
            output.transfer(None, &token, reverse, dry_run)?;
        }
    }
    if let Some(id) = &tx.project {
        let old = previous_overlay(before, id)?;
        if !tx.omit_overlay
            && let Some(next) = owner.expected.overlay_output(id)?
        {
            if reverse && tx.kind == Kind::Restore && old.is_none() && next.id.is_none() {
                check_absent_overlay(next.path.clone())?;
            }
            next.transfer(old.as_ref(), &owner.publication, reverse, dry_run)?;
        } else if let Some(old) = &old {
            let reason = if reverse {
                Reason::ProjectOverlayRestore
            } else {
                Reason::ProjectOverlayConflict
            };
            let err = |e| old.overlay_failure(reason, Some(e));
            let conflicted = if reverse {
                old.check().map_err(err)? != Found::Matching
            } else {
                old.remove(None, &owner.publication, dry_run, false)
                    .map_err(err)?
                    .conflict
                    .is_some()
            };
            if conflicted {
                return Err(old.overlay_failure(reason, None));
            }
        } else {
            check_absent_overlay(project::path(&owner.expected.data_dir, id, &owner.profile))?;
        }
    }
    let [spec, launcher, locator] = owner.expected.outputs(owner.outputs)?;
    let prior = &before.owner;
    if prior.state == State::Published {
        let old = prior.expected.launch_output(prior.outputs.spec)?;
        return spec.transfer(Some(&old), &owner.publication, reverse, dry_run);
    }
    for output in [launcher, locator, spec] {
        output.transfer(None, &owner.publication, reverse, dry_run)?;
    }
    Ok(())
}

fn rollback(
    dir: &Dir,
    mut owner: Owner,
    before: &Snapshot,
    dry_run: bool,
    automatic: bool,
) -> Checked<Owner> {
    let actual = root_identity(&owner.expected.root)?;
    if (actual.is_some() && actual != owner.root_id)
        || (before.owner.state == State::Published && actual != before.owner.root_id)
    {
        return Err(Reason::Ownership.err("native root conflicts with Profile ownership"));
    }
    let staged_root = if actual.is_none() && owner.root_id.is_some() {
        let parent = open_dir(
            parent(&owner.expected.root),
            false,
            "native roots directory",
        )
        .map_err(|e| Reason::Ownership.err(e))?
        .ok_or_else(|| Reason::Ownership.err("recorded staged root is missing"))?;
        let staged = parent.entry(format!(".pryce-{}-root", owner.publication));
        if let Some(meta) = fs::optional(std::fs::symlink_metadata(&staged))
            .map_err(|e| Reason::Ownership.io("staged root", e))?
        {
            let empty = meta.is_dir()
                && std::fs::read_dir(&staged).is_ok_and(|mut entries| entries.next().is_none());
            if !empty || Some(Identity::from(&meta)) != owner.root_id {
                return Err(
                    Reason::Ownership.err("staged native root conflicts with Profile ownership")
                );
            }
            Some((parent, staged))
        } else {
            None
        }
    } else {
        None
    };
    transfer_outputs(&owner, before, true, true, None)?;
    transfer_native(dir, &mut owner, before, true, true)?;
    if dry_run {
        return Ok(owner);
    }
    dir.sync()
        .map_err(|e| Reason::OperationFailed.io("cannot confirm pending Profile ownership", e))?;
    let delivered = transfer_native(dir, &mut owner, before, true, false)?;
    transfer_outputs(&owner, before, true, false, None)?;
    if let Some((parent, staged)) = staged_root
        && root_identity(&owner.expected.root)?.is_none()
        && std::fs::symlink_metadata(&staged)
            .is_ok_and(|meta| meta.is_dir() && Some(Identity::from(&meta)) == owner.root_id)
    {
        std::fs::remove_dir(staged)
            .and_then(|()| parent.sync())
            .map_err(|e| Reason::OperationFailed.io("cannot remove staged root", e))?;
    }
    let mut restored = before.owner.clone();
    restored.version = OWNER_VERSION;
    restored.root_id = actual;
    if automatic {
        restored.backup = owner.backup;
    }
    if delivered {
        merge_bindings(&mut restored, &owner.expected.plan, &owner.bindings)?;
    }
    restored.write(dir, false)?;
    Ok(restored)
}

fn check_unregistration(owner: &Owner, id: &str) -> Checked<bool> {
    Ok(owner
        .backup
        .as_ref()
        .map(|backup| backup.read(owner))
        .transpose()?
        .is_some_and(|before| before.owner.expected.projects.contains_key(id)))
}

fn commit(dir: &Dir, owner: &mut Owner, before: &Snapshot, invalidate_backup: bool) -> Checked<()> {
    let tx = owner.transaction.take().expect("transaction");
    let was_published = before.owner.state == State::Published;
    owner.retired = tx.before;
    match tx.kind {
        Kind::Apply => {
            owner.backup = owner.retired.clone().filter(|_| was_published);
            owner
                .bindings
                .retain(|id, saved| owner.expected.plan.owners.get(id) != Some(saved));
        }
        Kind::Restore => owner.backup = None,
        Kind::Unregister if invalidate_backup => owner.backup = None,
        Kind::Unregister => {}
        Kind::Clean => unreachable!(),
    }
    owner.state = State::Published;
    owner.native_stage = None;
    owner.write(dir, false)
}

fn run_forward(dir: &Dir, mut owner: Owner, before: &Snapshot, report: &mut Report) -> Checked<()> {
    let tx = owner.transaction.clone().expect("transaction");
    let result = (|| {
        let invalidate_backup = tx.kind == Kind::Unregister
            && check_unregistration(&owner, tx.project.as_deref().expect("unregistered project"))?;
        check_retained(&owner, before, false, Some(report))?;
        prepare_outputs(dir, &mut owner, before)?;
        ensure_root(dir, &mut owner)?;
        if tx.kind != Kind::Unregister {
            transfer_native(dir, &mut owner, before, false, false)?;
        }
        transfer_outputs(&owner, before, false, false, Some(report))?;
        commit(dir, &mut owner, before, invalidate_backup)
    })();
    let Err(error) = result else {
        publication(report, tx.kind, before);
        return await_cleanup(Some(dir), &mut owner, report);
    };
    let Some(visible) = Owner::read(
        dir,
        &owner.expected.data_dir,
        &owner.profile,
        Some(&owner.config_dir),
    )?
    else {
        return Err(error);
    };
    if visible.publication != owner.publication {
        return Err(error);
    }
    if visible.state == State::Published {
        publication(report, tx.kind, before);
        report.set("cleanup", "pending");
        return Err(Reason::PublicationOther.err(format!(
            "The Profile version is active, but publication durability could not be confirmed. {}",
            error.detail
        )));
    }
    let status = match tx.kind {
        Kind::Apply => match rollback(dir, visible, before, false, true) {
            Ok(restored) => match preflight_undo(&restored, false) {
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

fn publication(report: &mut Report, kind: Kind, before: &Snapshot) {
    let published = before.owner.state == State::Idle;
    report.set(
        "publication",
        if published { "published" } else { "updated" },
    );
    if kind == Kind::Restore {
        report.set("recovery", "none");
    }
}

fn discard_old_stage(output: &Output, token: &str, dry_run: bool) -> Checked<()> {
    let Some(dir) = open_dir(parent(&output.path), false, output.label)
        .map_err(|e| Reason::CleanupFailed.err(e))?
    else {
        return Ok(());
    };
    let path = dir.entry(output.stage_name(token));
    match output
        .check_at(&path, false)
        .map_err(|e| Reason::CleanupFailed.io(output.label, e))?
    {
        Found::Absent => Ok(()),
        Found::Matching if dry_run => Ok(()),
        Found::Matching => std::fs::remove_file(path)
            .and_then(|()| dir.sync())
            .map_err(|e| Reason::CleanupFailed.io(output.label, e)),
        Found::Replaced => Err(Reason::CleanupFailed.err(format!(
            "expired publication output conflict: {}",
            output.conflict().detail
        ))),
    }
}

pub(super) fn pending_cleanup(owner: &Owner) -> bool {
    owner.retired.is_some() || owner.expired_assets().is_some()
}

pub(super) fn check_cleanup(owner: &mut Owner, dir: Option<&Dir>) -> Checked<()> {
    if let Some(reference) = &owner.retired {
        let dry_run = dir.is_none();
        if let Some(dir) = dir {
            dir.sync().map_err(|e| {
                Reason::OperationFailed.io("cannot confirm committed Profile ownership", e)
            })?;
        }
        let before = reference.read(owner)?;
        let prior = &before.owner;
        if prior.state == State::Published {
            let launch = prior.expected.launch_output(prior.outputs.spec)?;
            discard_old_stage(&launch, &reference.token, dry_run)?;
            if let Some(id) = &before.project
                && let Some(output) = previous_overlay(&before, id)?
            {
                discard_old_stage(&output, &reference.token, dry_run)?;
            }
        }
        if owner.backup.as_ref() == Some(reference)
            && let Some(older) = &before.older
        {
            older.prune(owner, dry_run)?;
        }
    }
    let remove_asset = owner.expired_assets().is_some();
    if let Some(expired) = owner.expired_assets() {
        prune_asset(owner, expired, dir.is_none())?;
    }
    if let Some(dir) = dir {
        if remove_asset {
            owner.assets.remove(0);
        }
        if owner.retired.take().is_some() || remove_asset {
            owner.write(dir, false)?;
        }
    }

    Ok(())
}

pub(super) fn prune_asset(owner: &Owner, asset: &AssetGeneration, dry_run: bool) -> Checked<()> {
    let (issues, _) = asset.clean(&owner.expected, dry_run);
    if issues.is_empty() {
        Ok(())
    } else {
        Err(Reason::CleanupFailed.err(format!(
            "expired asset cleanup failed. {}. Move each conflicting entry aside, then retry the same apply.",
            issues.join("\npryce: ")
        )))
    }
}

pub(super) fn await_cleanup(
    dir: Option<&Dir>,
    owner: &mut Owner,
    report: &mut Report,
) -> Checked<()> {
    if pending_cleanup(owner) {
        report.set("cleanup", "pending");
        check_cleanup(owner, dir).map_err(|failure| {
            failure.with_detail(|error| format!("{error} The published Profile version is active."))
        })?;
        if dir.is_some() {
            report.set("cleanup", "cleaned");
        }
    }
    Ok(())
}

fn restore_project(now: &Spec, target: &Spec, missing: Option<&str>) -> Checked<Option<String>> {
    let mut changed = now
        .projects
        .keys()
        .chain(target.projects.keys())
        .filter(|id| {
            now.projects.get(*id) != target.projects.get(*id) || Some(id.as_str()) == missing
        })
        .collect::<Vec<_>>();
    changed.sort_unstable();
    changed.dedup();
    if changed.len() > 1 {
        return Err(Reason::RecoveryEvidence.err(
            "Profile recovery snapshot disagrees with multiple project registrations. Check the recorded Profile identity.",
        ));
    }
    Ok(changed.first().map(|id| (*id).clone()))
}

pub(super) fn check_registered_overlays(
    owner: &Owner,
    skip: Option<&str>,
    mut report: Option<&mut Report>,
) -> Checked<()> {
    for id in owner.expected.projects.keys() {
        if skip != Some(id.as_str())
            && let Some(output) = owner.expected.overlay_output(id)?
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

fn prepare_restore(owner: &Owner, target: &Snapshot, skip_inspect: bool) -> Checked<Prepared> {
    if !skip_inspect {
        inspect(&owner.expected, Some(owner))?;
    }
    let mut spec = target.owner.expected.clone();
    let project = restore_project(
        &owner.expected,
        &spec,
        target.project.as_deref().filter(|_| target.missing_overlay),
    )?;
    check_registered_overlays(owner, None, None)?;
    let omit_overlay = target.missing_overlay;
    if let Some(id) = &project {
        if owner.expected.overlay_output(id)?.is_none()
            && !omit_overlay
            && let Some(output) = spec.overlay_output(id)?
        {
            check_absent_overlay(output.path)?;
        }
        if !omit_overlay && let Some(registration) = spec.projects.get_mut(id) {
            registration.receipt = None;
        }
    }

    check_cleanup(&mut owner.clone(), None)?;

    let active = target.owner.assets.last();
    let mut reusable = None;
    let mut new_assets = None;
    if let Some(asset) = active {
        let mut missing = false;
        for (output, _) in asset.outputs(&spec) {
            match output
                .check()
                .map_err(|error| Reason::RecoveryConflict.err(error))?
            {
                Found::Matching => {}
                Found::Absent => missing = true,
                Found::Replaced => return Err(output.conflict()),
            }
        }
        if missing {
            let mut asset = asset.clone();
            asset.token = fs::token();
            for file in asset.files.values_mut() {
                file.id = None;
            }
            new_assets = Some(asset);
        } else {
            reusable = Some(&asset.token);
        }
    } else if !owner.assets.is_empty() {
        // The empty generation is explicit so assets from the version being left
        // remain addressable by a host already handed off.
        new_assets = Some(AssetGeneration {
            token: fs::token(),
            files: BTreeMap::new(),
        });
    }

    let missing = pi::absent(&spec.root, &owner.expected.plan)?;
    let old = without_rows(owner.expected.plan.clone(), &missing);
    let new = without_rows(spec.plan.clone(), &target.missing_native);
    if let Some(change) = pi::compare_models(&spec.root, &old, &new, false)? {
        check_native_reverse(&change)?;
    }

    let mut prepared = Prepared::new(
        spec,
        Some(owner),
        Kind::Restore,
        project,
        new_assets,
        missing,
        target.missing_native.clone(),
    )?;
    prepared
        .next
        .transaction
        .as_mut()
        .expect("transaction")
        .omit_overlay = omit_overlay;
    if let Some(token) = reusable {
        let index = prepared
            .next
            .assets
            .iter()
            .position(|item| &item.token == token)
            .ok_or_else(|| {
                Reason::RecoveryEvidence
                    .err("Profile recovery asset generation is no longer registered.")
            })?;
        let asset = prepared.next.assets.remove(index);
        prepared.next.assets.push(asset);
    }
    merge_bindings(&mut prepared.next, &owner.expected.plan, &owner.bindings)?;
    prepared.check_capacity()?;
    Ok(prepared)
}

fn report_target(
    report: &mut Report,
    next: &Owner,
    before: &Snapshot,
    target: &Owner,
) -> Checked<()> {
    let spec = &next.expected;
    let project = next
        .transaction
        .as_ref()
        .and_then(|tx| tx.project.as_deref());
    spec.report_outputs(report, true);
    let target_kind = if target.state == State::Idle {
        "idle"
    } else {
        "previous_publication"
    };
    report.set("recovery_target", target_kind);
    let path = project.map(|id| project::path(&spec.data_dir, id, &spec.profile));
    report.set("project_paths", path.as_slice());
    let (old, new) = native_plans(next, before);
    if pi::rows(&old)? != pi::rows(&new)? {
        let path = spec.root.join("models.json");
        report.set("models_path", &path);
        report.line(format_args!("Managed Pi models file: {path:?}"));
    }
    let old = before.owner.assets.last();
    let new = next.assets.last();
    if old.map(|asset| &asset.token) != new.map(|asset| &asset.token) {
        let paths = old
            .into_iter()
            .chain(new)
            .filter(|asset| !asset.files.is_empty())
            .map(|asset| spec.asset_dir(&asset.token))
            .collect::<Vec<_>>();
        for path in &paths {
            report.line(format_args!("Managed asset directory: {path:?}"));
        }
        report.set("asset_paths", paths);
    }
    if target.state == State::Published {
        report.line(format_args!("Target publication: {}", target.publication));
    }
    if let Some(id) = project
        && let Some(project) = [target, &before.owner, next]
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

pub(super) fn restore(config: &Path, command: &Command, report: &mut Report) -> Checked<()> {
    let data = config::clean_data(config)?;
    let unavailable =
        "No Profile recovery target is available. Apply a change before requesting a rollback.";
    let (dir, mut owner) = locked_owner(config, &data, &command.name, !command.dry_run)?
        .ok_or_else(|| Reason::NoRecoveryTarget.err(unavailable))?;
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
            report_target(report, &owner, &before, &before.owner)?;
            rollback(&dir, owner, &before, command.dry_run, false)?;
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
            .ok_or_else(|| Reason::RecoveryEvidence.err("Interrupted restore target is missing"))?
            .read(&owner)?;
        if owner.outputs.spec.is_none() {
            // No live transfer is authorized before staging the spec.
            transfer_outputs(&owner, &before, true, true, Some(report))?;
            if pi::absent(&owner.expected.root, &before.owner.expected.plan)?
                != before.missing_native
            {
                return Err(tx_native_error(Reason::NativeMissingRow.err("")));
            }
            let (old, new) = native_plans(&owner, &before);
            check_tx_models(&owner.expected.root, &old, &new)?;
            let base = before.staging_base(&owner);
            let prepared = prepare_restore(&base, &backup, false).map_err(tx_native_error)?;
            report_target(report, &prepared.next, &prepared.before, &backup.owner)?;
            if !command.dry_run {
                transfer_outputs(&owner, &before, true, false, None)?;
                prepared.execute(&dir, false, report)?;
            }
        } else {
            report_target(report, &owner, &before, &backup.owner)?;
            transfer_outputs(&owner, &before, false, true, Some(report))?;
            transfer_native(&dir, &mut owner, &before, false, true)?;
            if !command.dry_run {
                run_forward(&dir, owner, &before, report)?;
            }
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
        return Err(Reason::NoRecoveryTarget.err(unavailable));
    }
    if pending_cleanup(&owner) {
        report.set("cleanup", "pending");
    }
    let undo = preflight_undo(&owner, false)?.expect("published owner with backup");
    report_target(
        report,
        &undo.prepared.next,
        &undo.prepared.before,
        &undo.target.owner,
    )?;
    report.set("recovery", "available");
    if command.dry_run {
        report.set("publication", "would_publish");
        report.line("Would restore the previous publication.");
    } else {
        await_cleanup(Some(&dir), &mut owner, report)?;
        undo.prepared.execute(&dir, false, report)?;
        report.line("Restored the previous publication.");
    }
    Ok(())
}

pub(super) fn unregister(
    dir: &Dir,
    mut owner: Owner,
    path: &Path,
    dry_run: bool,
    report: &mut Report,
) -> Checked<()> {
    let pending = if let Some(tx) = &owner.transaction {
        if tx.kind != Kind::Unregister {
            return Err(owner.interrupted_error());
        }
        owner.check_interrupted()?;
        Some(tx.before.as_ref().expect("recorded before").read(&owner)?)
    } else {
        if owner.state == State::Publishing {
            return Err(owner.interrupted_error());
        }
        None
    };
    let prior = pending.as_ref().map_or(&owner, |before| &before.owner);
    let root = prior
        .expected
        .projects
        .values()
        .find(|p| p.root == path)
        .map_or_else(
            || project::canonical(path, true).map_err(|e| Reason::ProjectInvalidPath.err(e)),
            |p| Ok(p.root.clone()),
        )?;
    let id = project::id(&root);
    if pending
        .as_ref()
        .is_some_and(|before| before.project.as_deref() != Some(&id))
    {
        return Err(owner.interrupted_error());
    }
    match prior.expected.projects.get(&id) {
        Some(project) if project.root != root => {
            return Err(Reason::ProjectIdCollision
                .err("project ID collides with a different registered root"));
        }
        None => {
            report.line(format_args!("No registration at project root {root:?}."));
            return Ok(());
        }
        _ => {}
    }
    let revoke = check_unregistration(&owner, &id)?;
    report.set(
        "project_paths",
        [project::path(&prior.expected.data_dir, &id, &prior.profile)],
    );
    if let Some(before) = pending.as_ref()
        && owner.outputs.spec.is_some()
    {
        transfer_outputs(&owner, before, false, true, Some(report))?;
        if !dry_run {
            run_forward(dir, owner, before, report)?;
        }
    } else {
        let early = pending
            .map(|before| -> Checked<_> {
                transfer_outputs(&owner, &before, true, true, Some(report))?;
                let base = before.staging_base(&owner);
                Ok((std::mem::replace(&mut owner, base), before))
            })
            .transpose()?;
        inspect(&owner.expected, Some(&owner))?;
        check_registered_overlays(&owner, Some(&id), Some(report))?;
        let mut spec = owner.expected.clone();
        spec.projects.remove(&id);
        let prepared = Prepared::new(
            spec,
            Some(&owner),
            Kind::Unregister,
            Some(id),
            None,
            Vec::new(),
            Vec::new(),
        )?;
        prepared.check_capacity()?;
        await_cleanup(
            (!dry_run && early.is_none()).then_some(dir),
            &mut owner,
            report,
        )?;
        if !dry_run {
            if let Some((interrupted, before)) = &early {
                transfer_outputs(interrupted, before, true, false, None)?;
            }
            prepared.execute(dir, false, report)?;
        }
    }
    let action = if dry_run {
        "Would unregister"
    } else {
        "Unregistered"
    };
    if dry_run {
        report.set("publication", "would_publish");
        if revoke {
            report.set("recovery", "would_revoke");
            report.line("Would revoke recovery eligibility.");
        }
    }
    report.line(format_args!("{action} project {root:?}."));
    Ok(())
}

pub(super) fn clean_intent(dir: &Dir, owner: &mut Owner, dry_run: bool) -> Checked<()> {
    if let Some(tx) = &owner.transaction {
        return if tx.kind == Kind::Clean {
            if !dry_run {
                dir.sync().map_err(|e| {
                    Reason::OperationFailed.io("cannot confirm Profile clean intent", e)
                })?;
            }
            check_cleanup(owner, (!dry_run).then_some(dir))
        } else {
            if owner.v2_non_clean_tx() {
                owner.check_interrupted()?;
            }
            Err(Reason::PublicationIncomplete.err(
                "Another Profile operation is incomplete. Recover it or retry the recorded project cleanup before cleaning the Profile.",
            ))
        };
    }
    if dry_run || (owner.version == VERSION && owner.state == State::Publishing) {
        return check_cleanup(owner, None);
    }
    check_cleanup(owner, None)?;
    if owner.native_stage.is_some() {
        let plan = owner.native_plan()?.clone();
        owner.expected.plan = plan;
        owner.native_before = None;
        owner.native_stage = None;
    }
    owner.version = OWNER_VERSION;
    owner.state = State::Publishing;
    owner.backup = None;
    owner.transaction = Some(Transaction {
        kind: Kind::Clean,
        ..Transaction::default()
    });
    owner.write(dir, false)?;
    check_cleanup(owner, Some(dir))
}

pub(super) fn reconcile_legacy(dir: &Dir, owner: &mut Owner) -> Checked<()> {
    let (Some(receipt), Some(old)) = (owner.native_stage, owner.native_before.as_ref()) else {
        return Ok(());
    };
    let active = owner.native_plan()?.clone();
    let root = &owner.expected.root;
    let stage = pi::staged(root, &owner.publication, receipt)?;
    let discard = if let Some((models, path)) = stage
        && let Some(change) = pi::compare_models(root, old, &owner.expected.plan, true)?
        && fs::read(&path).is_ok_and(|bytes| bytes.as_deref() == Some(&change.bytes))
    {
        Some((models, path))
    } else {
        None
    };
    owner.expected.plan = active;
    owner.native_before = None;
    owner.native_stage = None;
    owner.write(dir, false)?;
    if let Some((models, path)) = discard
        && pi::model_identity(&path)? == Some(receipt)
    {
        std::fs::remove_file(path)
            .and_then(|()| models.sync())
            .map_err(|e| Reason::NativeModelsFormat.io("cannot remove staged models.json", e))?;
    }
    Ok(())
}
