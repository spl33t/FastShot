use crate::settings::Settings;
use anyhow::{Context, Result, bail};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*,
        Networking::WinHttp::*,
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::Threading::{
            CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, ReleaseMutex, WaitForSingleObject,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const LATEST_URL: &str = "https://api.github.com/repos/spl33t/FastShot/releases/latest";
pub const RELEASES_URL: &str = "https://github.com/spl33t/FastShot/releases";
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(30 * 60);
const CLEANUP_INTERVAL: Duration = Duration::from_secs(60 * 60);
const ACTIVE_POLL_INTERVAL: Duration = Duration::from_millis(500);
const MAX_DOWNLOAD_FAILURES: u8 = 3;
const MAX_EXE_SIZE: usize = 128 * 1024 * 1024;
const LEGACY_CACHE_RETENTION: Duration = Duration::from_secs(24 * 60 * 60);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const STARTUP_STABILITY: Duration = Duration::from_secs(10);
const STAGE_FILES: &[&str] = &[
    "next.exe",
    "previous.exe",
    "helper.exe",
    "apply.json",
    "ready",
    "stage.json",
    "trial.json",
    "started.json",
    "closed.json",
    "rollback-ready",
];
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
static TRIAL_CONTEXT: OnceLock<Option<TrialContext>> = OnceLock::new();
static TRAY_STARTED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

impl Release {
    fn retry_key(&self) -> String {
        let assets: Vec<_> = ["FastShot.exe", "SHA256SUMS.txt"]
            .into_iter()
            .map(|name| self.assets.iter().find(|asset| asset.name == name))
            .collect();
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(&self.tag_name, assets)).unwrap_or_default())
        )
    }

    fn version(&self) -> Result<Version> {
        let version = Version::parse(self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name))?;
        if self.draft || self.prerelease || !version.pre.is_empty() {
            bail!("Предварительные релизы не устанавливаются автоматически");
        }
        Ok(version)
    }

    pub fn is_newer(&self) -> bool {
        self.version().is_ok_and(|version| {
            version
                .cmp_precedence(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap())
                .is_gt()
        })
    }

    pub fn notes(&self) -> String {
        let notes = self.body.as_deref().unwrap_or_default();
        // The workflow appends build provenance after the user-facing changelog.
        let notes = notes
            .split("<!-- fastshot-actions-build:start -->")
            .next()
            .unwrap_or(notes)
            .trim();
        if notes.is_empty() {
            "Автор пока не добавил описание изменений к этому релизу.".into()
        } else {
            notes.replace('\n', "\r\n").replace("\r\r\n", "\r\n")
        }
    }

    fn asset(&self, name: &str) -> Result<&Asset> {
        let matching: Vec<_> = self
            .assets
            .iter()
            .filter(|asset| asset.name == name)
            .collect();
        if matching.len() != 1 {
            bail!("В релизе должен быть ровно один файл {name}");
        }
        let asset = matching[0];
        let url = url::Url::parse(&asset.browser_download_url)?;
        let prefix = format!("/spl33t/FastShot/releases/download/{}/", self.tag_name);
        if url.scheme() != "https"
            || url.host_str() != Some("github.com")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != format!("{prefix}{name}")
        {
            bail!("Неожиданный адрес файла релиза {name}");
        }
        Ok(asset)
    }

    fn validate(&self) -> Result<()> {
        self.version()?;
        let exe = self.asset("FastShot.exe")?;
        if exe.size < 1024 || exe.size > MAX_EXE_SIZE as u64 {
            bail!("Неожиданный размер FastShot.exe в релизе");
        }
        self.asset("SHA256SUMS.txt")?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Ready,
    Installing,
    Error,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Status {
    pub phase: Phase,
    pub message: String,
    pub release: Option<Release>,
    pub checked_at: Option<u64>,
    pub installed_version: Option<String>,
    failed_update: Option<FailedUpdate>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct FailedUpdate {
    key: String,
    count: u8,
    #[serde(default)]
    startup_failure: bool,
}

impl Status {
    fn download_blocked(&self, release: &Release) -> bool {
        self.failed_update.as_ref().is_some_and(|failure| {
            failure.key == release.retry_key() && failure.count >= MAX_DOWNLOAD_FAILURES
        })
    }

    fn record_download_failure(&mut self) {
        let Some(release) = &self.release else {
            return;
        };
        let key = release.retry_key();
        let count = self
            .failed_update
            .as_ref()
            .filter(|failure| failure.key == key)
            .map_or(1, |failure| failure.count.saturating_add(1));
        self.failed_update = Some(FailedUpdate {
            key,
            count,
            startup_failure: false,
        });
    }

    pub fn load() -> Result<Self> {
        Self::load_from(&status_path()?)
    }

    fn load_from(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Checking | Phase::Downloading | Phase::Ready | Phase::Installing
        )
    }

    fn save(&self) -> Result<()> {
        write_json(&status_path()?, self)
    }
}

fn status_path() -> Result<PathBuf> {
    Ok(Settings::path()?.with_file_name("update-status.json"))
}

fn pending_path() -> Result<PathBuf> {
    Ok(Settings::path()?.with_file_name("pending-update.json"))
}

fn pending_message(auto_update: bool) -> &'static str {
    if auto_update {
        "Обновление готово. Будет установлено при следующем запуске."
    } else {
        "Обновление скачано. Автообновление отключено; доступна ручная установка."
    }
}

#[derive(Deserialize, Serialize)]
struct Pending {
    target: PathBuf,
    directory: PathBuf,
    sha256: String,
    release: Release,
}

impl Pending {
    fn validate(&self, target: &Path) -> Result<()> {
        if self.target.canonicalize()? != target.canonicalize()? {
            bail!("Скачанное обновление предназначено для другой копии FastShot");
        }
        validate_stage(&self.directory, target)?;
        self.release.validate()?;
        let candidate = self.directory.join("next.exe");
        let metadata = fs::symlink_metadata(&candidate)?;
        let asset = self.release.asset("FastShot.exe")?;
        if !metadata.file_type().is_file() || metadata.len() != asset.size {
            bail!("Размер скачанного обновления изменился");
        }
        if let Some(digest) = &asset.digest
            && !digest.eq_ignore_ascii_case(&format!("sha256:{}", self.sha256))
        {
            bail!("SHA-256 кэша не совпадает с описанием релиза");
        }
        verify_executable(&fs::read(candidate)?, &self.sha256)
    }

    fn into_staged(self) -> Result<Staged> {
        let lease = StageLease::acquire(&self.directory)?;
        Ok(Staged {
            target: self.target,
            directory: self.directory,
            sha256: self.sha256,
            keep: true,
            lease: Some(lease),
        })
    }
}

fn restore_pending(path: &Path, target: &Path) -> Result<Option<Pending>> {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let pending: Pending = serde_json::from_slice(&data)?;
    // A portable executable can be moved or another copy can use this config.
    // Such a copy must not install or remove another executable's cached update.
    if pending.target.canonicalize().ok().as_ref() != Some(&target.canonicalize()?) {
        return Ok(None);
    }
    pending.validate(target)?;
    if !pending.release.is_newer() {
        fs::remove_file(path)?;
        remove_stage_files(&pending.directory, target);
        return Ok(None);
    }
    Ok(Some(pending))
}

fn clear_pending(directory: &Path, target: &Path) {
    let Ok(path) = pending_path() else {
        return;
    };
    let Ok(data) = fs::read(&path) else {
        return;
    };
    let Ok(pending) = serde_json::from_slice::<Pending>(&data) else {
        return;
    };
    if pending.directory == directory && pending.target == target {
        let _ = fs::remove_file(path);
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let parent = path.parent().context("Не указана папка обновления")?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(
        "update-{}-{}.tmp",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(&serde_json::to_vec(value)?)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

struct OsHandle(HANDLE);
impl Drop for OsHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn named_mutex(name: &str) -> Result<(OsHandle, bool)> {
    let handle = unsafe { CreateMutexW(None, false, &HSTRING::from(name))? };
    let exists = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
    Ok((OsHandle(handle), exists))
}

fn stage_key(directory: &Path) -> String {
    let identity = directory
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .and_then(|parent| directory.file_name().map(|name| parent.join(name)))
        .unwrap_or_else(|| directory.to_owned());
    format!(
        "{:x}",
        Sha256::digest(identity.to_string_lossy().to_lowercase().as_bytes())
    )
}

// Serialize starting an operation with collection of the same directory. The
// long-lived lease itself can move between worker/UI threads.
struct StageGate(OsHandle);
impl StageGate {
    fn enter(directory: &Path) -> Result<Self> {
        let (handle, _) = named_mutex(&format!(
            "Local\\FastShot.StageGate.{}",
            stage_key(directory)
        ))?;
        match unsafe { WaitForSingleObject(handle.0, 5000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
            _ => bail!("Папка обновления занята"),
        }
    }
}
impl Drop for StageGate {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0.0);
        }
    }
}

struct StageLease {
    _handle: OsHandle,
}
// This handle keeps a named object alive; it never owns the Windows mutex.
// Closing it is valid on any thread. StageGate ownership remains thread-local.
unsafe impl Send for StageLease {}
impl StageLease {
    fn try_acquire(directory: &Path) -> Result<Option<Self>> {
        let _gate = StageGate::enter(directory)?;
        let (handle, active) = named_mutex(&format!(
            "Local\\FastShot.LiveStage.{}",
            stage_key(directory)
        ))?;
        Ok((!active).then_some(Self { _handle: handle }))
    }
    fn acquire(directory: &Path) -> Result<Self> {
        let _gate = StageGate::enter(directory)?;
        let (handle, _) = named_mutex(&format!(
            "Local\\FastShot.LiveStage.{}",
            stage_key(directory)
        ))?;
        Ok(Self { _handle: handle })
    }
}

#[derive(Deserialize, Serialize)]
struct StageOwner {
    target: PathBuf,
    pending_file: PathBuf,
}

fn write_stage_owner(directory: &Path, target: &Path, pending_file: &Path) -> Result<()> {
    write_json(
        &directory.join("stage.json"),
        &StageOwner {
            target: target.to_owned(),
            pending_file: pending_file.to_owned(),
        },
    )
}

fn pending_references(path: &Path, directory: &Path, target: &Path) -> bool {
    fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<Pending>(&data).ok())
        .is_some_and(|pending| {
            pending.directory == directory
                && pending.target.canonicalize().ok() == target.canonicalize().ok()
        })
}

fn temporary_owner(path: &Path) -> Option<u32> {
    let name = path
        .file_name()?
        .to_str()?
        .strip_prefix("update-")?
        .strip_suffix(".tmp")?;
    let (pid, counter) = name.split_once('-')?;
    counter.parse::<u64>().ok()?;
    pid.parse().ok()
}

fn process_may_be_alive(pid: u32) -> bool {
    match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(handle) => {
            let handle = OsHandle(handle);
            (unsafe { WaitForSingleObject(handle.0, 0) }) != WAIT_OBJECT_0
        }
        Err(error) => error.code() != ERROR_INVALID_PARAMETER.to_hresult(),
    }
}

fn cleanup_cache(target: &Path, pending_file: &Path) {
    if let Some(parent) = target.parent()
        && let Ok(entries) = fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            if !entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".FastShot-update-"))
            {
                continue;
            }
            let directory = entry.path();
            if validate_stage(&directory, target).is_err()
                || pending_references(pending_file, &directory, target)
                || trial_needs_backup(&directory)
            {
                continue;
            }
            let owner = fs::read(directory.join("stage.json"))
                .ok()
                .and_then(|data| serde_json::from_slice::<StageOwner>(&data).ok());
            if let Some(owner) = owner {
                if owner.target.canonicalize().ok() != target.canonicalize().ok()
                    || pending_references(&owner.pending_file, &directory, target)
                {
                    continue;
                }
            } else {
                // Older builds had no ownership record. Only collect their
                // numeric names after a grace period and after the creator exits.
                let creator = directory
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_prefix(".FastShot-update-"))
                    .and_then(|name| name.split_once('-'))
                    .and_then(|(pid, counter)| {
                        counter
                            .parse::<u64>()
                            .ok()
                            .and_then(|_| pid.parse::<u32>().ok())
                    });
                let old = entry
                    .metadata()
                    .ok()
                    .and_then(|metadata| metadata.modified().ok())
                    .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                    .is_some_and(|age| age >= LEGACY_CACHE_RETENTION);
                if !old || !creator.is_some_and(|pid| !process_may_be_alive(pid)) {
                    continue;
                }
            }
            remove_stage_files(&directory, target);
        }
    }
    if let Some(parent) = pending_file.parent()
        && let Ok(entries) = fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            if temporary_owner(&entry.path()).is_some_and(|pid| !process_may_be_alive(pid))
                && entry.file_type().is_ok_and(|kind| kind.is_file())
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

enum Reply {
    Checked(Result<Option<Release>, String>),
    Downloaded(Result<Staged, String>),
}

pub struct Manager {
    pub status: Status,
    _lock: OsHandle,
    sender: mpsc::Sender<Reply>,
    receiver: mpsc::Receiver<Reply>,
    next_auto: Instant,
    next_cleanup: Instant,
    automatic: bool,
    staged: Option<Staged>,
    status_file: PathBuf,
    pending_file: PathBuf,
    target: PathBuf,
    install_requested: bool,
    awaiting_health: bool,
}

impl Manager {
    pub fn new() -> Result<Option<Self>> {
        let handle = unsafe {
            CreateMutexW(
                None,
                false,
                &HSTRING::from(format!(
                    "Local\\FastShot.Updates.{}",
                    Settings::instance_key()?
                )),
            )?
        };
        let already_exists = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
        let lock = OsHandle(handle);
        if already_exists {
            return Ok(None);
        }
        Ok(Some(Self::open(
            lock,
            std::env::current_exe()?,
            status_path()?,
            pending_path()?,
            Settings::load()?.auto_update,
        )?))
    }

    fn open(
        lock: OsHandle,
        target: PathBuf,
        status_file: PathBuf,
        pending_file: PathBuf,
        auto_update: bool,
    ) -> Result<Self> {
        let mut status = Status::load_from(&status_file).unwrap_or_default();
        let staged = match restore_pending(&pending_file, &target) {
            Ok(Some(pending)) => {
                status.release = Some(pending.release.clone());
                if status.phase != Phase::Error {
                    status.phase = Phase::Ready;
                    status.message = pending_message(auto_update).into();
                }
                Some(pending.into_staged()?)
            }
            Ok(None) => None,
            Err(error) => {
                // A broken cache must never prevent the app from starting.
                let _ = fs::remove_file(&pending_file);
                status.record_download_failure();
                status.phase = Phase::Error;
                status.message = format!("Скачанное обновление отменено: {error:#}");
                None
            }
        };
        cleanup_cache(&target, &pending_file);
        let awaiting_health = status.phase == Phase::Installing && trial_context().is_some();
        if staged.is_none() && status.phase != Phase::Error && !awaiting_health {
            status.phase = Phase::Idle;
            status.message =
                if status.installed_version.as_deref() == Some(env!("CARGO_PKG_VERSION")) {
                    format!("FastShot обновлён до v{}", env!("CARGO_PKG_VERSION"))
                } else {
                    "Нажмите «Проверить обновления»".into()
                };
        }
        write_json(&status_file, &status)?;
        let (sender, receiver) = mpsc::channel();
        Ok(Self {
            status,
            _lock: lock,
            sender,
            receiver,
            next_auto: Instant::now(),
            next_cleanup: Instant::now() + CLEANUP_INTERVAL,
            automatic: false,
            staged,
            status_file,
            pending_file,
            target,
            install_requested: false,
            awaiting_health,
        })
    }

    fn set_status(&mut self, phase: Phase, message: impl Into<String>) {
        self.status.phase = phase;
        self.status.message = message.into();
        let _ = write_json(&self.status_file, &self.status);
    }

    pub fn check(&mut self, automatic: bool) {
        if self.status.busy() {
            return;
        }
        self.automatic = automatic;
        self.next_auto = Instant::now() + CHECK_INTERVAL;
        self.set_status(Phase::Checking, "Проверяем релизы на GitHub…");
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let _ = sender.send(Reply::Checked(
                check_latest().map_err(|error| format!("{error:#}")),
            ));
        });
    }

    pub fn install(&mut self) -> bool {
        if self.staged.is_some() {
            self.automatic = false;
            self.install_requested = true;
            self.set_status(
                Phase::Ready,
                "Обновление готово. Ожидаем завершения захвата…",
            );
            return true;
        }
        if self.status.busy() {
            return false;
        }
        let Some(release) = self.status.release.clone().filter(Release::is_newer) else {
            return false;
        };
        self.automatic = false;
        self.install_requested = true;
        self.download(release);
        true
    }

    fn download(&mut self, release: Release) {
        self.set_status(
            Phase::Downloading,
            "Скачиваем обновление и проверяем SHA-256…",
        );
        let sender = self.sender.clone();
        let target = self.target.clone();
        let pending_file = self.pending_file.clone();
        std::thread::spawn(move || {
            cleanup_cache(&target, &pending_file);
            let result = stage_release(&release).map_err(|error| format!("{error:#}"));
            // Dropping an undelivered Staged also removes its files.
            let _ = sender.send(Reply::Downloaded(result));
        });
    }

    /// Sleep until scheduled work when idle; only active jobs need short polling.
    pub fn poll_interval(&self, auto_update: bool) -> Duration {
        if self.awaiting_health
            || self.install_requested
            || matches!(
                self.status.phase,
                Phase::Checking | Phase::Downloading | Phase::Installing
            )
        {
            return ACTIVE_POLL_INTERVAL;
        }
        let mut deadline = self.next_cleanup;
        if auto_update && automatic_updates_allowed() && self.staged.is_none() {
            deadline = deadline.min(self.next_auto);
        }
        deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1))
    }

    pub fn tick(&mut self, auto_update: bool) {
        if self.awaiting_health {
            if let Ok(status) = Status::load_from(&self.status_file)
                && status.phase != Phase::Installing
            {
                self.status = status;
                self.awaiting_health = false;
            } else if let Some(context) = trial_context()
                && StageLease::try_acquire(&context.directory).is_ok_and(|lease| lease.is_some())
            {
                self.awaiting_health = false;
                self.fail(
                    "Проверка запуска прервана. Резервная версия сохранена для следующего запуска.",
                );
            }
        }
        if Instant::now() >= self.next_cleanup {
            self.next_cleanup = Instant::now() + CLEANUP_INTERVAL;
            let target = self.target.clone();
            let pending_file = self.pending_file.clone();
            std::thread::spawn(move || cleanup_cache(&target, &pending_file));
        }
        while let Ok(reply) = self.receiver.try_recv() {
            match reply {
                Reply::Checked(Ok(release)) => {
                    self.status.checked_at = Some(
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs(),
                    );
                    self.status.release = release;
                    if let Some(release) = self.status.release.clone().filter(Release::is_newer) {
                        self.set_status(
                            Phase::Idle,
                            format!("Доступна новая версия {}", release.tag_name),
                        );
                        if self.automatic && auto_update {
                            if self.status.download_blocked(&release) {
                                let message = if self
                                    .status
                                    .failed_update
                                    .as_ref()
                                    .is_some_and(|failure| failure.startup_failure)
                                {
                                    "Эта версия завершилась с ошибкой при запуске. Ожидаем исправленный релиз; ручной повтор доступен."
                                } else {
                                    "Три попытки обновления завершились ошибкой. Ожидаем исправленный релиз; ручной повтор доступен."
                                };
                                self.set_status(Phase::Error, message);
                            } else {
                                self.download(release);
                            }
                        }
                    } else {
                        self.set_status(
                            Phase::Idle,
                            if self.status.release.is_some() {
                                "Установлена последняя версия"
                            } else {
                                "Стабильных релизов пока нет"
                            },
                        );
                    }
                }
                Reply::Downloaded(Ok(mut staged)) => {
                    let result = (|| {
                        if staged.lease.is_none() {
                            staged.lease = Some(StageLease::acquire(&staged.directory)?);
                        }
                        write_stage_owner(&staged.directory, &self.target, &self.pending_file)?;
                        let pending = Pending {
                            target: self.target.clone(),
                            directory: staged.directory.clone(),
                            sha256: staged.sha256.clone(),
                            release: self
                                .status
                                .release
                                .clone()
                                .context("Нет описания скачанного релиза")?,
                        };
                        pending.validate(&self.target)?;
                        write_json(&self.pending_file, &pending)
                    })();
                    match result {
                        Ok(()) => {
                            // The verified download now survives quitting and rebooting.
                            staged.keep = true;
                            self.staged = Some(staged);
                            self.status.failed_update = None;
                            cleanup_cache(&self.target, &self.pending_file);
                            self.set_status(
                                Phase::Ready,
                                if self.install_requested {
                                    "Обновление готово. Ожидаем завершения захвата…"
                                } else {
                                    pending_message(auto_update)
                                },
                            );
                        }
                        Err(error) => self
                            .fail_download(format!("Не удалось сохранить обновление: {error:#}")),
                    }
                }
                Reply::Checked(Err(error)) => self.fail(error),
                Reply::Downloaded(Err(error)) => self.fail_download(error),
            }
        }
        if self.staged.is_some() && !self.install_requested && self.status.phase != Phase::Error {
            let message = pending_message(auto_update);
            if self.status.message != message {
                self.set_status(Phase::Ready, message);
            }
        }
        if auto_update
            && automatic_updates_allowed()
            && self.staged.is_none()
            && !self.status.busy()
            && Instant::now() >= self.next_auto
        {
            self.check(true);
        }
    }

    pub fn ready_for_manual_install(&self, capture_active: bool) -> bool {
        self.install_requested && self.staged.is_some() && !capture_active
    }

    pub fn apply_pending_on_startup(&mut self) -> Result<bool> {
        if self.staged.is_none() {
            return Ok(false);
        }
        self.launch(vec![std::process::id()], false)?;
        Ok(true)
    }

    pub fn launch_requested(&mut self, parents: Vec<u32>, reopen_settings: bool) -> Result<()> {
        if !self.install_requested {
            bail!("Перезапуск для обновления не был запрошен пользователем");
        }
        self.launch(parents, reopen_settings)
    }

    // Called only after captures are idle. The helper acknowledges that it opened
    // handles to all old processes before the UI is allowed to shut down.
    fn launch(&mut self, parents: Vec<u32>, reopen_settings: bool) -> Result<()> {
        let verified = (|| -> Result<Pending> {
            let staged = self.staged.as_ref().context("Обновление ещё не скачано")?;
            let pending: Pending = serde_json::from_slice(&fs::read(&self.pending_file)?)?;
            pending.validate(&self.target)?;
            if pending.directory != staged.directory || pending.sha256 != staged.sha256 {
                bail!("Скачанное обновление изменилось. Повторите проверку.");
            }
            Ok(pending)
        })();
        let pending = match verified {
            Ok(pending) => pending,
            Err(error) => {
                let _ = fs::remove_file(&self.pending_file);
                if let Some(mut staged) = self.staged.take() {
                    staged.keep = false;
                }
                self.status.record_download_failure();
                return Err(error);
            }
        };
        let staged = self.staged.as_mut().context("Обновление ещё не скачано")?;
        let helper = staged.directory.join("helper.exe");
        match fs::remove_file(staged.directory.join("ready")) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        fs::copy(std::env::current_exe()?, &helper)?;
        let job = Job {
            target: self.target.clone(),
            sha256: staged.sha256.clone(),
            parents,
            reopen_settings,
            release: Some(pending.release),
        };
        write_json(&staged.directory.join("apply.json"), &job)?;
        self.status.phase = Phase::Installing;
        self.status.message = "Устанавливаем обновление. FastShot сейчас перезапустится…".into();
        write_json(&self.status_file, &self.status)?;
        let mut child = Command::new(helper)
            .arg("--apply-update")
            .arg(staged.directory.join("apply.json"))
            .creation_flags(0x08000000)
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(8);
        while !staged.directory.join("ready").is_file() {
            if child.try_wait()?.is_some() || Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Не удалось запустить помощник обновления");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        staged.keep = true;
        Ok(())
    }

    pub fn fail(&mut self, error: impl Into<String>) {
        self.install_requested = false;
        self.next_auto = Instant::now() + RETRY_INTERVAL;
        self.set_status(Phase::Error, error);
    }

    fn fail_download(&mut self, error: impl Into<String>) {
        self.status.record_download_failure();
        let mut message = error.into();
        if self
            .status
            .release
            .as_ref()
            .is_some_and(|release| self.status.download_blocked(release))
        {
            message.push_str(
                " Автоповторы этого файла остановлены после трёх ошибок. Доступен ручной повтор.",
            );
        }
        self.fail(message);
    }
}

pub fn automatic_updates_allowed() -> bool {
    // Isolated UI tests and debug builds must never replace their executable.
    !cfg!(debug_assertions)
        && std::env::var_os("FASTSHOT_CONFIG_DIR").is_none()
        && !std::env::current_exe().is_ok_and(|path| {
            path.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("target"))
        })
}

pub fn startup_updates_allowed() -> bool {
    // Background checks are also disabled for isolated configs. A previously
    // verified cache may still be applied on a normal launch of a portable copy.
    !cfg!(debug_assertions)
        && !std::env::current_exe().is_ok_and(|path| {
            path.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("target"))
        })
}

fn check_latest() -> Result<Option<Release>> {
    let (status, data) = fetch(LATEST_URL, 2 * 1024 * 1024)?;
    if status == 404 {
        return Ok(None);
    }
    require_success(status)?;
    let release: Release =
        serde_json::from_slice(&data).context("GitHub вернул некорректное описание релиза")?;
    // Notes are still available if a release has no Windows binary yet.
    release.version()?;
    Ok(Some(release))
}

fn require_success(status: u32) -> Result<()> {
    match status {
        200 => Ok(()),
        403 | 429 => bail!("GitHub ограничил запросы. Повторите проверку позже."),
        _ => bail!("Не удалось получить обновление с GitHub (HTTP {status})"),
    }
}

struct HttpHandle(*mut std::ffi::c_void);
impl HttpHandle {
    fn new(raw: *mut std::ffi::c_void) -> Result<Self> {
        if raw.is_null() {
            return Err(windows::core::Error::from_win32().into());
        }
        Ok(Self(raw))
    }
}
impl Drop for HttpHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn fetch(address: &str, limit: usize) -> Result<(u32, Vec<u8>)> {
    let url = url::Url::parse(address)?;
    if url.scheme() != "https" || !matches!(url.host_str(), Some("api.github.com" | "github.com")) {
        bail!("Обновления разрешены только по HTTPS с GitHub");
    }
    unsafe {
        let session = HttpHandle::new(WinHttpOpen(
            &HSTRING::from(concat!("FastShot/", env!("CARGO_PKG_VERSION"))),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 10000, 15000, 15000)?;
        let connection = HttpHandle::new(WinHttpConnect(
            session.0,
            &HSTRING::from(url.host_str().unwrap()),
            443,
            0,
        ))?;
        let request = HttpHandle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(&url[url::Position::BeforePath..]),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&policy.to_ne_bytes()),
        )?;
        WinHttpSendRequest(
            request.0,
            Some(
                &"Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ),
            None,
            0,
            0,
            0,
        )?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(std::ptr::from_mut(&mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )?;
        let mut response = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let mut buffer = [0u8; 64 * 1024];
            let mut read = 0;
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            )?;
            if read == 0 {
                break;
            }
            if response.len() + read as usize > limit {
                bail!("Файл обновления превышает допустимый размер");
            }
            if Instant::now() >= deadline {
                bail!("Истекло время скачивания обновления");
            }
            response.extend_from_slice(&buffer[..read as usize]);
        }
        Ok((status, response))
    }
}

fn download(release: &Release) -> Result<(Vec<u8>, String)> {
    release.validate()?;
    let (status, sums) = fetch(
        &release.asset("SHA256SUMS.txt")?.browser_download_url,
        64 * 1024,
    )?;
    require_success(status)?;
    let expected = checksum(&sums)?;
    let asset = release.asset("FastShot.exe")?;
    if let Some(digest) = &asset.digest
        && !digest.eq_ignore_ascii_case(&format!("sha256:{expected}"))
    {
        bail!("Контрольные суммы GitHub и SHA256SUMS.txt не совпадают");
    }
    let (status, bytes) = fetch(&asset.browser_download_url, MAX_EXE_SIZE)?;
    require_success(status)?;
    if bytes.len() as u64 != asset.size {
        bail!("FastShot.exe скачан не полностью");
    }
    verify_executable(&bytes, &expected)?;
    Ok((bytes, expected))
}

fn checksum(bytes: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
    let mut matching = text.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?;
        (name.trim_start_matches('*') == "FastShot.exe" && parts.next().is_none()).then_some(hash)
    });
    let hash = matching
        .next()
        .context("В SHA256SUMS.txt отсутствует FastShot.exe")?;
    if matching.next().is_some()
        || hash.len() != 64
        || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        bail!("Некорректная SHA-256 для FastShot.exe");
    }
    Ok(hash.to_ascii_lowercase())
}

fn verify_executable(bytes: &[u8], expected: &str) -> Result<()> {
    if format!("{:x}", Sha256::digest(bytes)) != expected {
        bail!("SHA-256 скачанного файла не совпадает. Обновление отменено.");
    }
    let offset = bytes
        .get(0x3c..0x40)
        .map(|data| u32::from_le_bytes(data.try_into().unwrap()) as usize);
    if !bytes.starts_with(b"MZ")
        || offset.and_then(|offset| bytes.get(offset..offset.saturating_add(6)))
            != Some(&b"PE\0\0\x64\x86"[..])
    {
        bail!("Скачанный файл не является программой Windows x64");
    }
    Ok(())
}

struct Staged {
    target: PathBuf,
    directory: PathBuf,
    sha256: String,
    keep: bool,
    lease: Option<StageLease>,
}
impl Drop for Staged {
    fn drop(&mut self) {
        self.lease.take();
        if !self.keep {
            remove_stage_files(&self.directory, &self.target);
        }
    }
}

fn stage_release(release: &Release) -> Result<Staged> {
    let target = std::env::current_exe()?;
    let directory = target
        .parent()
        .context("Не найдена папка FastShot")?
        .join(format!(
            ".FastShot-update-{}-{}",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
    let lease = StageLease::acquire(&directory)?;
    // Check write access before spending bandwidth; never request elevation.
    fs::create_dir(&directory).context("Нет доступа к папке программы. Переместите FastShot в папку с правом записи или обновите файл вручную.")?;
    let mut staged = Staged {
        target,
        directory,
        sha256: String::new(),
        keep: false,
        lease: Some(lease),
    };
    write_stage_owner(&staged.directory, &staged.target, &pending_path()?)?;
    let (bytes, hash) = download(release)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(staged.directory.join("next.exe"))?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    staged.sha256 = hash;
    Ok(staged)
}

#[derive(Deserialize, Serialize)]
struct Job {
    target: PathBuf,
    sha256: String,
    parents: Vec<u32>,
    reopen_settings: bool,
    #[serde(default)]
    release: Option<Release>,
}

fn replace_file(source: &Path, destination: &Path) -> Result<()> {
    unsafe {
        MoveFileExW(
            &HSTRING::from(source.as_os_str()),
            &HSTRING::from(destination.as_os_str()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )?;
    }
    Ok(())
}

fn validate_stage(directory: &Path, target: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(directory)?;
    if !metadata.file_type().is_dir()
        || metadata.file_attributes() & 0x400 != 0 // Never follow directory junctions/reparse points.
        || !directory
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".FastShot-update-"))
        || directory
            .parent()
            .context("Нет папки обновления")?
            .canonicalize()?
            != target
                .parent()
                .context("Нет папки программы")?
                .canonicalize()?
        || !target.is_absolute()
        || !target
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        bail!("Некорректная папка обновления");
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum TrialState {
    Pending,
    Healthy,
    RolledBack,
    Superseded,
}

#[derive(Deserialize, Serialize)]
struct Trial {
    target: PathBuf,
    previous_sha256: String,
    candidate_sha256: String,
    previous_version: String,
    release: Option<Release>,
    nonce: String,
    state: TrialState,
}

struct TrialContext {
    directory: PathBuf,
    nonce: String,
}

#[derive(Deserialize, Serialize)]
struct TrialSignal {
    nonce: String,
    pid: u32,
}

fn trial_context() -> Option<&'static TrialContext> {
    TRIAL_CONTEXT.get().and_then(Option::as_ref)
}

fn trial_needs_backup(directory: &Path) -> bool {
    match fs::read(directory.join("trial.json")) {
        Ok(data) => serde_json::from_slice::<Trial>(&data)
            .map_or(true, |trial| trial.state == TrialState::Pending),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    }
}

pub fn prepare_trial(directory: PathBuf) -> Result<()> {
    let target = std::env::current_exe()?;
    validate_stage(&directory, &target)?;
    let trial: Trial = serde_json::from_slice(&fs::read(directory.join("trial.json"))?)?;
    if trial.state != TrialState::Pending
        || trial.target.canonicalize()? != target.canonicalize()?
    {
        bail!("Некорректное подтверждение запуска обновления");
    }
    verify_executable(&fs::read(&target)?, &trial.candidate_sha256)?;
    TRIAL_CONTEXT
        .set(Some(TrialContext {
            directory: directory.clone(),
            nonce: trial.nonce,
        }))
        .map_err(|_| anyhow::anyhow!("Проверка запуска уже начата"))?;
    cleanup_after_restart(directory);
    Ok(())
}

pub fn report_tray_started() -> Result<()> {
    let Some(context) = trial_context() else {
        return Ok(());
    };
    if TRAY_STARTED.load(Ordering::Acquire) {
        return Ok(());
    }
    write_json(
        &context.directory.join("started.json"),
        &TrialSignal {
            nonce: context.nonce.clone(),
            pid: std::process::id(),
        },
    )?;
    TRAY_STARTED.store(true, Ordering::Release);
    Ok(())
}

pub fn report_clean_exit() {
    let Some(context) = trial_context() else {
        return;
    };
    if !trial_needs_backup(&context.directory) {
        return;
    }
    // A confirmed update's directory may already have been collected.
    if context.directory.join("trial.json").is_file() {
        let _ = report_tray_started();
        let _ = write_json(
            &context.directory.join("closed.json"),
            &TrialSignal {
                nonce: context.nonce.clone(),
                pid: std::process::id(),
            },
        );
    }
}

fn signal_matches(path: &Path, nonce: &str, pid: u32) -> bool {
    fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice::<TrialSignal>(&data).ok())
        .is_some_and(|signal| signal.nonce == nonce && signal.pid == pid)
}

#[derive(Debug, PartialEq, Eq)]
enum HealthDecision {
    Wait,
    HealthyRunning,
    CleanExit,
    Rollback,
}

fn health_decision(
    exit_success: Option<bool>,
    ready: bool,
    clean_exit: bool,
    elapsed: Duration,
    stable_for: Duration,
) -> HealthDecision {
    if let Some(success) = exit_success {
        return if success && ready && clean_exit {
            HealthDecision::CleanExit
        } else {
            HealthDecision::Rollback
        };
    }
    if ready && stable_for >= STARTUP_STABILITY {
        return HealthDecision::HealthyRunning;
    }
    if !ready && elapsed >= STARTUP_TIMEOUT {
        return HealthDecision::Rollback;
    }
    HealthDecision::Wait
}

fn watch_trial(child: &mut Child, directory: &Path, trial: &Trial) -> Result<HealthDecision> {
    let start = Instant::now();
    let mut ready_at = None;
    loop {
        let ready = signal_matches(&directory.join("started.json"), &trial.nonce, child.id());
        if ready && ready_at.is_none() {
            ready_at = Some(Instant::now());
        }
        let exit = child.try_wait()?.map(|status| status.success());
        let clean_exit = signal_matches(&directory.join("closed.json"), &trial.nonce, child.id());
        let decision = health_decision(
            exit,
            ready,
            clean_exit,
            start.elapsed(),
            ready_at.map_or(Duration::ZERO, |time| time.elapsed()),
        );
        if decision != HealthDecision::Wait {
            if decision == HealthDecision::Rollback && exit.is_none() {
                // Only terminate the new process we launched, never an existing instance.
                child.kill()?;
                child.wait()?;
            }
            return Ok(decision);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn rollback_status(trial: &Trial, mut status: Status) -> Status {
    status.phase = Phase::Error;
    status.message = "Новая версия завершилась с ошибкой при запуске. Восстановлена предыдущая; автоустановка этого файла приостановлена.".into();
    status.installed_version = Some(trial.previous_version.clone());
    if let Some(release) = &trial.release {
        status.release = Some(release.clone());
        status.failed_update = Some(FailedUpdate {
            key: release.retry_key(),
            count: MAX_DOWNLOAD_FAILURES,
            startup_failure: true,
        });
    }
    status
}

fn save_rollback_status(trial: &Trial) {
    let _ = rollback_status(trial, Status::load().unwrap_or_default()).save();
}

fn restore_previous(directory: &Path, trial: &mut Trial) -> Result<()> {
    let current_hash = format!("{:x}", Sha256::digest(fs::read(&trial.target)?));
    if current_hash != trial.previous_sha256 {
        if current_hash != trial.candidate_sha256 {
            bail!("Файл программы уже заменён другой версией; откат отменён");
        }
        let backup = directory.join("previous.exe");
        verify_executable(&fs::read(&backup)?, &trial.previous_sha256)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match replace_file(&backup, &trial.target) {
                Ok(()) => break,
                Err(error) if Instant::now() >= deadline => {
                    return Err(error)
                        .context("Не удалось восстановить резервную версию; она сохранена");
                }
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
    }
    trial.state = TrialState::RolledBack;
    let _ = write_json(&directory.join("trial.json"), trial);
    Ok(())
}

pub fn rollback_update(path: &Path, parent: u32) -> Result<()> {
    let directory = std::env::current_exe()?
        .parent()
        .context("Нет папки восстановления")?
        .to_owned();
    if path != directory.join("trial.json") || parent == 0 || parent == std::process::id() {
        bail!("Некорректное восстановление");
    }
    let mut trial: Trial = serde_json::from_slice(&fs::read(path)?)?;
    if trial.state != TrialState::Pending {
        bail!("Обновление уже подтверждено");
    }
    validate_stage(&directory, &trial.target)?;
    let _lease = StageLease::acquire(&directory)?;
    let process = OsHandle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, parent)? });
    fs::write(directory.join("rollback-ready"), b"ready")?;
    if unsafe { WaitForSingleObject(process.0, 60000) } != WAIT_OBJECT_0 {
        bail!("Прежний запуск ещё работает");
    }
    restore_previous(&directory, &mut trial)?;
    save_rollback_status(&trial);
    restart(&trial.target, &directory, false)
}

pub fn recover_interrupted_trial() -> Result<bool> {
    let target = std::env::current_exe()?;
    let entries = fs::read_dir(target.parent().context("Нет папки программы")?)?;
    for entry in entries.flatten() {
        let directory = entry.path();
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(".FastShot-update-"))
            || validate_stage(&directory, &target).is_err()
        {
            continue;
        }
        let Ok(data) = fs::read(directory.join("trial.json")) else {
            continue;
        };
        let Ok(mut trial) = serde_json::from_slice::<Trial>(&data) else {
            continue;
        };
        if trial.state != TrialState::Pending
            || trial.target.canonicalize().ok() != target.canonicalize().ok()
        {
            continue;
        }
        let Some(_lease) = StageLease::try_acquire(&directory)? else {
            continue;
        };
        let current_hash = format!("{:x}", Sha256::digest(fs::read(&target)?));
        if current_hash == trial.previous_sha256 {
            restore_previous(&directory, &mut trial)?;
            save_rollback_status(&trial);
            return Ok(false);
        }
        if current_hash != trial.candidate_sha256 {
            trial.state = TrialState::Superseded;
            write_json(&directory.join("trial.json"), &trial)?;
            continue;
        }
        let backup = directory.join("previous.exe");
        verify_executable(&fs::read(&backup)?, &trial.previous_sha256)?;
        let helper = directory.join("helper.exe");
        fs::copy(backup, &helper)?;
        let ready = directory.join("rollback-ready");
        let _ = fs::remove_file(&ready);
        let mut child = Command::new(helper)
            .arg("--rollback-update")
            .arg(directory.join("trial.json"))
            .arg(std::process::id().to_string())
            .creation_flags(0x08000000)
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(8);
        while !ready.is_file() {
            if child.try_wait()?.is_some() || Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Не удалось запустить восстановление прежней версии");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        return Ok(true);
    }
    Ok(false)
}

pub fn apply_update(path: &Path) -> Result<()> {
    let directory = std::env::current_exe()?
        .parent()
        .context("Нет папки помощника")?
        .to_owned();
    if path != directory.join("apply.json") {
        bail!("Некорректный файл обновления");
    }
    let job: Job = serde_json::from_slice(&fs::read(path)?)?;
    validate_stage(&directory, &job.target)?;
    let stage_lease = StageLease::acquire(&directory)?;
    // Different configuration directories may run the same portable executable.
    // Only one helper may replace that file, regardless of the configuration.
    let target_key = format!(
        "{:x}",
        Sha256::digest(
            job.target
                .canonicalize()?
                .to_string_lossy()
                .to_lowercase()
                .as_bytes()
        )
    );
    let handle = unsafe {
        CreateMutexW(
            None,
            false,
            &HSTRING::from(format!("Local\\FastShot.Install.{target_key}")),
        )?
    };
    let already_exists = unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
    let _install_lock = OsHandle(handle);
    if already_exists {
        bail!("Другое обновление FastShot уже выполняется");
    }
    if job.parents.is_empty() || job.parents.contains(&std::process::id()) {
        bail!("Некорректные процессы обновления");
    }
    let mut processes = Vec::new();
    for pid in &job.parents {
        match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, *pid) } {
            Ok(handle) => processes.push(OsHandle(handle)),
            Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => {}
            Err(error) => return Err(error.into()),
        }
    }
    verify_executable(&fs::read(directory.join("next.exe"))?, &job.sha256)?;
    fs::write(directory.join("ready"), b"ready")?;
    for process in &processes {
        if unsafe { WaitForSingleObject(process.0, 60000) } != WAIT_OBJECT_0 {
            // An old process is still alive: leave it running and don't restart.
            let mut status = Status::load().unwrap_or_default();
            status.phase = Phase::Error;
            status.message =
                "Обновление отложено: FastShot ещё работает. Повторите установку.".into();
            let _ = status.save();
            drop(stage_lease);
            remove_stage_files(&directory, &job.target);
            return Ok(());
        }
    }
    let mut trial = None;
    let result = install_staged(&directory, &job, |previous_sha256| {
        let record = Trial {
            target: job.target.clone(),
            previous_sha256: previous_sha256.to_owned(),
            candidate_sha256: job.sha256.clone(),
            previous_version: env!("CARGO_PKG_VERSION").into(),
            release: job.release.clone(),
            nonce: format!(
                "{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            state: TrialState::Pending,
        };
        write_json(&directory.join("trial.json"), &record)?;
        trial = Some(record);
        Ok(())
    });
    let mut status = Status::load().unwrap_or_default();
    if let Err(error) = result {
        if let Some(mut trial) = trial {
            trial.state = TrialState::RolledBack;
            let _ = write_json(&directory.join("trial.json"), &trial);
        }
        status.phase = Phase::Error;
        status.message = format!("Обновление не установлено: {error:#}");
        let _ = status.save();
        return restart(&job.target, &directory, job.reopen_settings);
    }
    let mut trial = trial.context("Не сохранена резервная версия")?;
    clear_pending(&directory, &job.target);
    status.phase = Phase::Installing;
    status.message = "Проверяем запуск новой версии…".into();
    status.installed_version = None;
    status.release = job.release.clone().or(status.release);
    let _ = status.save();
    let observation = match Command::new(&job.target)
        .arg("--update-trial")
        .arg(&directory)
        .creation_flags(0x08000000)
        .spawn()
    {
        Ok(mut child) => watch_trial(&mut child, &directory, &trial),
        Err(error) => Err(error.into()),
    };
    match observation {
        Ok(decision @ (HealthDecision::HealthyRunning | HealthDecision::CleanExit)) => {
            let still_running = decision == HealthDecision::HealthyRunning;
            trial.state = TrialState::Healthy;
            write_json(&directory.join("trial.json"), &trial)?;
            status.phase = Phase::Idle;
            status.message = "Обновление установлено, запуск проверен".into();
            status.installed_version = trial
                .release
                .as_ref()
                .map(|release| release.tag_name.trim_start_matches('v').to_owned());
            status.failed_update = None;
            let _ = status.save();
            if still_running && job.reopen_settings {
                let _ = Command::new(&job.target)
                    .arg("--settings")
                    .creation_flags(0x08000000)
                    .spawn();
            }
        }
        Ok(HealthDecision::Rollback) | Err(_) => {
            restore_previous(&directory, &mut trial)?;
            save_rollback_status(&trial);
            restart(&job.target, &directory, job.reopen_settings)?;
        }
        Ok(HealthDecision::Wait) => unreachable!(),
    }
    Ok(())
}

fn install_staged(
    directory: &Path,
    job: &Job,
    before_replace: impl FnOnce(&str) -> Result<()>,
) -> Result<()> {
    let candidate = directory.join("next.exe");
    verify_executable(&fs::read(&candidate)?, &job.sha256)?;
    fs::copy(&job.target, directory.join("previous.exe"))
        .context("Не удалось сохранить прежнюю версию")?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(directory.join("previous.exe"))?
        .sync_all()?;
    let previous_sha256 = format!(
        "{:x}",
        Sha256::digest(fs::read(directory.join("previous.exe"))?)
    );
    before_replace(&previous_sha256)?;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match replace_file(&candidate, &job.target) {
            Ok(()) => return Ok(()),
            Err(error) if Instant::now() >= deadline => {
                return Err(error)
                    .context("Не удалось заменить FastShot.exe. Прежняя версия сохранена.");
            }
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

fn restart(target: &Path, directory: &Path, reopen_settings: bool) -> Result<()> {
    Command::new(target)
        .arg("--cleanup-update")
        .arg(directory)
        .creation_flags(0x08000000)
        .spawn()
        .context("Не удалось перезапустить FastShot")?;
    if reopen_settings {
        let _ = Command::new(target)
            .arg("--settings")
            .creation_flags(0x08000000)
            .spawn();
    }
    Ok(())
}

fn remove_stage_files(directory: &Path, target: &Path) {
    if validate_stage(directory, target).is_err() {
        return;
    }
    let Ok(_gate) = StageGate::enter(directory) else {
        return;
    };
    let Ok((_lease, in_use)) = named_mutex(&format!(
        "Local\\FastShot.LiveStage.{}",
        stage_key(directory)
    )) else {
        return;
    };
    if in_use {
        return;
    }
    if trial_needs_backup(directory) {
        return;
    }
    // Recheck after acquiring the collection gate: a downloader might have
    // published a pending manifest and exited since the initial directory scan.
    if let Ok(data) = fs::read(directory.join("stage.json"))
        && let Ok(owner) = serde_json::from_slice::<StageOwner>(&data)
        && pending_references(&owner.pending_file, directory, target)
    {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut files = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return;
        };
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            return;
        };
        let known = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| STAGE_FILES.contains(&name))
            || temporary_owner(&path).is_some();
        if !known || !metadata.file_type().is_file() || metadata.file_attributes() & 0x400 != 0 {
            return;
        }
        files.push(path);
    }
    // Older helpers have no lease. Windows refuses write access while their
    // executable is mapped into a running process, so leave that entire stage.
    let _helper = match OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(4)
        .open(directory.join("helper.exe"))
    {
        Ok(file) => Some(file),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return,
    };
    for path in files {
        let _ = fs::remove_file(path);
    }
    drop(_helper);
    let _ = fs::remove_dir(directory);
}

pub fn cleanup_after_restart(directory: PathBuf) {
    let Ok(target) = std::env::current_exe() else {
        return;
    };
    if validate_stage(&directory, &target).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..240 {
            remove_stage_files(&directory, &target);
            if !directory.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
}

pub fn smoke_check() -> Result<()> {
    let Some(release) = check_latest()? else {
        println!("GitHub: no stable releases yet");
        return Ok(());
    };
    println!(
        "GitHub latest: {} (newer: {})",
        release.tag_name,
        release.is_newer()
    );
    let (bytes, checksum) = download(&release)?;
    println!(
        "Windows x64 asset: {} bytes, SHA-256 {checksum}: OK",
        bytes.len()
    );
    println!(
        "Release changelog: {} characters",
        release.notes().chars().count()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        serde_json::from_value(serde_json::json!({
            "tag_name": tag,
            "body": "- Исправлен захват\n- Added updates\n\n<!-- fastshot-actions-build:start -->\nBuild provenance",
            "assets": [
                {"name": "FastShot.exe", "size": 2048, "browser_download_url": format!("https://github.com/spl33t/FastShot/releases/download/{tag}/FastShot.exe")},
                {"name": "SHA256SUMS.txt", "size": 200, "browser_download_url": format!("https://github.com/spl33t/FastShot/releases/download/{tag}/SHA256SUMS.txt")}
            ]
        })).unwrap()
    }

    fn executable() -> Vec<u8> {
        let mut bytes = vec![0u8; 2048];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&128u32.to_le_bytes());
        bytes[128..134].copy_from_slice(b"PE\0\0\x64\x86");
        bytes
    }

    fn manager(directory: &Path) -> Manager {
        let target = directory.join("FastShot.exe");
        if !target.exists() {
            fs::write(&target, b"old executable").unwrap();
        }
        let mut manager = Manager::open(
            OsHandle(unsafe { CreateMutexW(None, false, PCWSTR::null()).unwrap() }),
            target,
            directory.join("status.json"),
            directory.join("pending.json"),
            true,
        )
        .unwrap();
        manager.next_auto = Instant::now() + CHECK_INTERVAL;
        manager
    }

    fn completed_download(manager: &Manager, directory: &Path) -> PathBuf {
        let stage = directory.join(".FastShot-update-fixture");
        fs::create_dir(&stage).unwrap();
        let bytes = executable();
        fs::write(stage.join("next.exe"), &bytes).unwrap();
        manager
            .sender
            .send(Reply::Downloaded(Ok(Staged {
                target: manager.target.clone(),
                directory: stage.clone(),
                sha256: format!("{:x}", Sha256::digest(bytes)),
                keep: false,
                lease: None,
            })))
            .ok()
            .unwrap();
        stage
    }

    #[test]
    fn versions_use_semantic_precedence_and_never_downgrade_or_install_prereleases() {
        assert!(release("v0.10.0").is_newer());
        assert!(!release("v0.1.99").is_newer());
        assert!(!release(&format!("v{}", env!("CARGO_PKG_VERSION"))).is_newer());
        assert!(!release(&format!("v{}+rebuilt", env!("CARGO_PKG_VERSION"))).is_newer());
        for tag in ["v99.0.0-rc.1", "nonsense", "v1/../../FastShot.exe"] {
            assert!(!release(tag).is_newer());
        }
        let mut candidate = release("v99.0.0");
        candidate.prerelease = true;
        assert!(!candidate.is_newer());
        candidate.prerelease = false;
        candidate.draft = true;
        assert!(!candidate.is_newer());
    }

    #[test]
    fn release_downloads_are_bound_to_this_repository_and_expected_asset_names() {
        let valid = release("v1.0.0");
        valid.validate().unwrap();
        for address in [
            "http://github.com/spl33t/FastShot/releases/download/v1.0.0/FastShot.exe",
            "https://example.com/spl33t/FastShot/releases/download/v1.0.0/FastShot.exe",
            "https://github.com/other/FastShot/releases/download/v1.0.0/FastShot.exe",
            "https://github.com/spl33t/FastShot/releases/download/v0.1.0/FastShot.exe",
            "https://github.com/spl33t/FastShot/releases/download/v1.0.0/Other.exe",
            "https://user@github.com/spl33t/FastShot/releases/download/v1.0.0/FastShot.exe",
            "https://github.com/spl33t/FastShot/releases/download/v1.0.0/FastShot.exe?download=1",
        ] {
            let mut candidate = valid.clone();
            candidate.assets[0].browser_download_url = address.into();
            assert!(candidate.validate().is_err(), "{address}");
        }
        let mut candidate = valid.clone();
        candidate.assets.push(candidate.assets[0].clone());
        assert!(candidate.validate().is_err());
        let mut candidate = valid.clone();
        candidate.assets.pop();
        assert!(candidate.validate().is_err());
        let mut candidate = valid;
        candidate.assets[0].size = MAX_EXE_SIZE as u64 + 1;
        assert!(candidate.validate().is_err());
    }

    #[test]
    fn checksums_require_one_unambiguous_executable_entry_and_matching_x64_bytes() {
        let bytes = executable();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        for manifest in [
            format!("{hash}  FastShot.exe\r\n"),
            format!("\u{feff}{} *FastShot.exe\n", hash.to_uppercase()),
        ] {
            assert_eq!(checksum(manifest.as_bytes()).unwrap(), hash);
        }
        for manifest in [
            format!("{hash}  Other.exe"),
            "bad  FastShot.exe".into(),
            format!("{hash}  FastShot.exe\n{hash}  FastShot.exe"),
            format!("{}  FastShot.exe", "g".repeat(64)),
        ] {
            assert!(checksum(manifest.as_bytes()).is_err());
        }
        verify_executable(&bytes, &hash).unwrap();
        let mut corrupt = bytes.clone();
        corrupt[2047] = 1;
        assert!(verify_executable(&corrupt, &hash).is_err());
        let mut wrong_arch = bytes;
        wrong_arch[132] = 0x4c;
        let hash = format!("{:x}", Sha256::digest(&wrong_arch));
        assert!(verify_executable(&wrong_arch, &hash).is_err());
    }

    #[test]
    fn release_notes_preserve_unicode_and_omit_build_provenance() {
        assert_eq!(
            release("v1.0.0").notes(),
            "- Исправлен захват\r\n- Added updates"
        );
        let mut candidate = release("v1.0.0");
        candidate.body = None;
        assert!(!candidate.notes().is_empty());
    }

    #[test]
    fn idle_scheduler_sleeps_but_active_jobs_and_startup_verification_stay_responsive() {
        let directory = crate::settings::tests::directory("update-poll-schedule");
        fs::create_dir_all(&directory).unwrap();
        let mut manager = manager(&directory);
        // An overdue automatic check must not cause a wake loop after opt out.
        manager.next_auto = Instant::now() - Duration::from_secs(1);
        assert!(manager.poll_interval(false) > Duration::from_secs(59 * 60));
        for phase in [Phase::Checking, Phase::Downloading, Phase::Installing] {
            manager.status.phase = phase;
            assert_eq!(manager.poll_interval(false), ACTIVE_POLL_INTERVAL);
        }
        // Keeping a downloaded update for next launch requires no busy polling.
        manager.status.phase = Phase::Ready;
        assert!(manager.poll_interval(false) > Duration::from_secs(59 * 60));
        manager.install_requested = true;
        assert_eq!(manager.poll_interval(false), ACTIVE_POLL_INTERVAL);
        manager.install_requested = false;
        manager.awaiting_health = true;
        assert_eq!(manager.poll_interval(false), ACTIVE_POLL_INTERVAL);
        manager.awaiting_health = false;
        manager.next_cleanup = Instant::now() - Duration::from_secs(1);
        assert_eq!(manager.poll_interval(false), Duration::from_millis(1));
        drop(manager);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn opting_out_stops_automatic_download_but_keeps_an_already_verified_cache() {
        let directory = crate::settings::tests::directory("update-opt-out");
        fs::create_dir_all(&directory).unwrap();
        let mut manager = manager(&directory);
        manager.automatic = true;
        manager.status.phase = Phase::Checking;
        manager
            .sender
            .send(Reply::Checked(Ok(Some(release("v99.0.0")))))
            .unwrap();
        manager.tick(false);
        assert_eq!(manager.status.phase, Phase::Idle);
        assert!(manager.status.checked_at.is_some());
        assert!(manager.staged.is_none());
        let staged = completed_download(&manager, &directory);
        manager.tick(false);
        assert_eq!(manager.status.phase, Phase::Ready);
        assert!(staged.join("next.exe").exists());
        assert!(!manager.ready_for_manual_install(false));
        assert!(manager.status.message.contains("отключено"));
        assert!(manager.install());
        assert!(manager.ready_for_manual_install(false));
        drop(manager);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn background_cache_never_requests_a_restart_and_manual_install_waits_for_capture() {
        let directory = crate::settings::tests::directory("update-idle");
        fs::create_dir_all(&directory).unwrap();
        let mut manager = manager(&directory);
        manager.staged = Some(Staged {
            target: manager.target.clone(),
            directory: directory.join("stage"),
            sha256: "unused".into(),
            keep: false,
            lease: None,
        });
        manager.status.phase = Phase::Ready;
        assert!(!manager.ready_for_manual_install(false));
        manager.automatic = true;
        assert!(!manager.ready_for_manual_install(false));
        assert!(manager.launch_requested(vec![1], false).is_err());
        assert!(manager.install());
        assert!(!manager.automatic);
        assert!(!manager.ready_for_manual_install(true));
        assert!(manager.ready_for_manual_install(false));
        drop(manager);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn downloaded_update_survives_exit_and_reopens_as_pending_without_restart_request() {
        let directory = crate::settings::tests::directory("pending-survives-exit");
        fs::create_dir_all(&directory).unwrap();
        let mut first = manager(&directory);
        first.status.release = Some(release("v99.0.0"));
        first.automatic = true;
        let stage = completed_download(&first, &directory);
        first.tick(true);
        assert_eq!(first.status.phase, Phase::Ready);
        assert!(!first.ready_for_manual_install(false));
        assert!(first.status.message.contains("следующем запуске"));
        drop(first);
        assert!(stage.join("next.exe").exists());
        let mut next = manager(&directory);
        assert_eq!(next.status.phase, Phase::Ready);
        assert!(next.staged.is_some());
        assert!(!next.ready_for_manual_install(false));
        next.tick(true);
        assert!(!next.ready_for_manual_install(false));
        assert!(next.install());
        assert!(next.ready_for_manual_install(false));
        drop(next);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn corrupted_pending_binary_is_rejected_without_touching_installed_executable() {
        let directory = crate::settings::tests::directory("pending-corruption");
        fs::create_dir_all(&directory).unwrap();
        let mut first = manager(&directory);
        first.status.release = Some(release("v99.0.0"));
        let stage = completed_download(&first, &directory);
        first.tick(true);
        drop(first);
        fs::write(stage.join("next.exe"), vec![0u8; 2048]).unwrap();
        let next = manager(&directory);
        assert_eq!(next.status.phase, Phase::Error);
        assert!(next.staged.is_none());
        assert!(!directory.join("pending.json").exists());
        assert!(!stage.exists());
        assert_eq!(
            fs::read(directory.join("FastShot.exe")).unwrap(),
            b"old executable"
        );
        drop(next);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn pending_cache_is_bound_to_the_executable_and_old_versions_are_never_applied() {
        let directory = crate::settings::tests::directory("pending-target");
        fs::create_dir_all(&directory).unwrap();
        let mut first = manager(&directory);
        first.status.release = Some(release("v99.0.0"));
        let stage = completed_download(&first, &directory);
        first.tick(true);
        drop(first);
        let other_target = directory.join("Other.exe");
        fs::write(&other_target, b"other").unwrap();
        let pending_file = directory.join("pending.json");
        assert!(
            restore_pending(&pending_file, &other_target)
                .unwrap()
                .is_none()
        );
        assert!(pending_file.exists());
        assert!(stage.exists());
        let mut pending: Pending =
            serde_json::from_slice(&fs::read(&pending_file).unwrap()).unwrap();
        pending.release = release("v0.1.0");
        write_json(&pending_file, &pending).unwrap();
        assert!(
            restore_pending(&pending_file, &directory.join("FastShot.exe"))
                .unwrap()
                .is_none()
        );
        assert!(!pending_file.exists());
        assert!(!stage.exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn errors_preserve_changelog_and_back_off_without_disabling_manual_retry() {
        let directory = crate::settings::tests::directory("update-error");
        fs::create_dir_all(&directory).unwrap();
        let mut manager = manager(&directory);
        manager.status.release = Some(release("v99.0.0"));
        manager
            .sender
            .send(Reply::Downloaded(Err("network unavailable".into())))
            .ok()
            .unwrap();
        manager.tick(true);
        assert_eq!(manager.status.phase, Phase::Error);
        assert_eq!(manager.status.message, "network unavailable");
        assert!(manager.status.release.unwrap().is_newer());
        assert!(manager.next_auto > Instant::now() + Duration::from_secs(60));
        let status: Status =
            serde_json::from_slice(&fs::read(directory.join("status.json")).unwrap()).unwrap();
        assert_eq!(status.phase, Phase::Error);
        assert!(!status.busy());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn replacement_preserves_old_binary_and_rejects_tampering_before_touching_target() {
        let directory = crate::settings::tests::directory("update-replacement");
        fs::create_dir_all(&directory).unwrap();
        let stage = directory.join(".FastShot-update-fixture");
        fs::create_dir(&stage).unwrap();
        let target = directory.join("FastShot.exe");
        fs::write(&target, b"old executable").unwrap();
        let bytes = executable();
        fs::write(stage.join("next.exe"), &bytes).unwrap();
        let mut job = Job {
            target: target.clone(),
            sha256: "0".repeat(64),
            parents: vec![1],
            reopen_settings: false,
            release: None,
        };
        validate_stage(&stage, &target).unwrap();
        assert!(validate_stage(&directory, &target).is_err());
        assert!(validate_stage(&stage, &directory.join("different").join("FastShot.exe")).is_err());
        assert!(install_staged(&stage, &job, |_| Ok(())).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old executable");
        assert!(!stage.join("previous.exe").exists());
        job.sha256 = format!("{:x}", Sha256::digest(&bytes));
        install_staged(&stage, &job, |_| Ok(())).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(
            fs::read(stage.join("previous.exe")).unwrap(),
            b"old executable"
        );
        assert!(!stage.join("next.exe").exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn orphan_collection_waits_for_download_and_helper_leases_and_preserves_unrelated_files() {
        let directory = crate::settings::tests::directory("cache-leases");
        fs::create_dir_all(&directory).unwrap();
        let manager = manager(&directory);
        let stage = directory.join(".FastShot-update-orphan");
        fs::create_dir(&stage).unwrap();
        write_stage_owner(&stage, &manager.target, &manager.pending_file).unwrap();
        for name in STAGE_FILES
            .iter()
            .filter(|name| !matches!(**name, "stage.json" | "trial.json"))
        {
            fs::write(stage.join(name), b"orphan fixture").unwrap();
        }
        fs::write(directory.join("user-notes.txt"), b"keep user files").unwrap();
        let download = StageLease::acquire(&stage).unwrap();
        let helper = StageLease::acquire(&stage.canonicalize().unwrap()).unwrap();
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(stage.join("next.exe").exists());
        drop(download);
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(stage.join("previous.exe").exists());
        drop(helper);
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(!stage.exists());
        assert_eq!(
            fs::read(directory.join("user-notes.txt")).unwrap(),
            b"keep user files"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn collection_preserves_pending_update_from_another_config_and_unknown_directory_contents() {
        let directory = crate::settings::tests::directory("cache-foreign");
        fs::create_dir_all(&directory).unwrap();
        let manager = manager(&directory);
        let stage = directory.join(".FastShot-update-other-config");
        fs::create_dir(&stage).unwrap();
        let other_pending = directory.join("other-config").join("pending-update.json");
        write_stage_owner(&stage, &manager.target, &other_pending).unwrap();
        fs::write(stage.join("next.exe"), b"keep pending").unwrap();
        write_json(
            &other_pending,
            &Pending {
                target: manager.target.clone(),
                directory: stage.clone(),
                sha256: "unused".into(),
                release: release("v99.0.0"),
            },
        )
        .unwrap();
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(stage.join("next.exe").exists());
        fs::remove_file(other_pending).unwrap();
        fs::write(stage.join("personal-file.txt"), b"not owned by the updater").unwrap();
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(stage.join("next.exe").exists());
        assert!(stage.join("personal-file.txt").exists());
        fs::remove_file(stage.join("personal-file.txt")).unwrap();
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(!stage.exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn interrupted_json_writes_and_old_legacy_downloads_are_collected_conservatively() {
        let directory = crate::settings::tests::directory("cache-legacy");
        fs::create_dir_all(&directory).unwrap();
        let manager = manager(&directory);
        let old = directory.join(".FastShot-update-4294967295-1");
        let recent = directory.join(".FastShot-update-4294967295-2");
        for stage in [&old, &recent] {
            fs::create_dir(stage).unwrap();
            fs::write(stage.join("next.exe"), b"partial download").unwrap();
        }
        let old_file = OpenOptions::new()
            .access_mode(0x100) // FILE_WRITE_ATTRIBUTES for the directory timestamp fixture.
            .custom_flags(0x02000000)
            .open(&old)
            .unwrap();
        old_file
            .set_modified(SystemTime::now() - LEGACY_CACHE_RETENTION - Duration::from_secs(60))
            .unwrap();
        drop(old_file);
        let abandoned_json = directory.join("update-4294967295-7.tmp");
        let active_json = directory.join(format!("update-{}-7.tmp", std::process::id()));
        fs::write(&abandoned_json, b"unfinished JSON").unwrap();
        fs::write(&active_json, b"active writer").unwrap();
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(!old.exists());
        assert!(recent.exists());
        assert!(!abandoned_json.exists());
        assert!(active_json.exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn failed_downloads_stop_automatic_retries_but_allow_fixed_assets_and_manual_retries() {
        let directory = crate::settings::tests::directory("download-retry-limit");
        fs::create_dir_all(&directory).unwrap();
        let mut manager = manager(&directory);
        let candidate = release("v99.0.0");
        manager.status.release = Some(candidate.clone());
        for failure in 1..=MAX_DOWNLOAD_FAILURES {
            manager
                .sender
                .send(Reply::Downloaded(Err("checksum failure".into())))
                .ok()
                .unwrap();
            manager.tick(true);
            assert_eq!(
                manager.status.failed_update.as_ref().unwrap().count,
                failure
            );
            assert_eq!(
                manager.status.download_blocked(&candidate),
                failure == MAX_DOWNLOAD_FAILURES
            );
        }
        assert!(manager.status.message.contains("остановлены"));
        drop(manager);
        let mut manager = self::manager(&directory);
        assert!(manager.status.download_blocked(&candidate));
        let mut fixed = candidate.clone();
        fixed.assets[0].digest = Some(format!("sha256:{}", "a".repeat(64)));
        assert!(!manager.status.download_blocked(&fixed));
        assert!(!manager.status.download_blocked(&release("v99.0.1")));
        manager.automatic = true;
        manager
            .sender
            .send(Reply::Checked(Ok(Some(candidate))))
            .unwrap();
        manager.tick(true);
        assert_eq!(manager.status.phase, Phase::Error);
        assert!(manager.staged.is_none());
        // Simulate an explicit retry without making a network request.
        manager.install_requested = true;
        completed_download(&manager, &directory);
        manager.tick(true);
        assert!(manager.ready_for_manual_install(false));
        assert!(manager.status.failed_update.is_none());
        drop(manager);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn corrupting_a_ready_cache_during_runtime_removes_it_before_manual_handoff() {
        let directory = crate::settings::tests::directory("cache-runtime-corruption");
        fs::create_dir_all(&directory).unwrap();
        let mut manager = manager(&directory);
        manager.status.release = Some(release("v99.0.0"));
        let stage = completed_download(&manager, &directory);
        manager.tick(true);
        fs::write(stage.join("next.exe"), b"damaged").unwrap();
        assert!(manager.install());
        assert!(manager.launch_requested(vec![1], false).is_err());
        assert!(manager.staged.is_none());
        assert!(!manager.pending_file.exists());
        assert!(!stage.exists());
        assert_eq!(fs::read(&manager.target).unwrap(), b"old executable");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn health_check_requires_ready_and_stability_and_respects_an_intentional_exit() {
        let zero = Duration::ZERO;
        assert_eq!(
            health_decision(None, false, false, zero, zero),
            HealthDecision::Wait
        );
        assert_eq!(
            health_decision(None, false, false, STARTUP_TIMEOUT, zero),
            HealthDecision::Rollback
        );
        assert_eq!(
            health_decision(
                None,
                true,
                false,
                STARTUP_TIMEOUT,
                STARTUP_STABILITY - Duration::from_millis(1)
            ),
            HealthDecision::Wait
        );
        assert_eq!(
            health_decision(None, true, false, STARTUP_TIMEOUT, STARTUP_STABILITY),
            HealthDecision::HealthyRunning
        );
        assert_eq!(
            health_decision(
                Some(false),
                true,
                false,
                STARTUP_STABILITY,
                STARTUP_STABILITY
            ),
            HealthDecision::Rollback
        );
        assert_eq!(
            health_decision(Some(true), false, false, zero, zero),
            HealthDecision::Rollback
        );
        assert_eq!(
            health_decision(Some(true), true, false, zero, zero),
            HealthDecision::Rollback
        );
        assert_eq!(
            health_decision(Some(true), true, true, zero, zero),
            HealthDecision::CleanExit
        );
    }

    #[test]
    fn health_signals_are_bound_to_the_new_process_and_unique_install_attempt() {
        let directory = crate::settings::tests::directory("trial-signals");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("started.json");
        write_json(
            &path,
            &TrialSignal {
                nonce: "new-attempt".into(),
                pid: 1234,
            },
        )
        .unwrap();
        assert!(signal_matches(&path, "new-attempt", 1234));
        assert!(!signal_matches(&path, "old-attempt", 1234));
        assert!(!signal_matches(&path, "new-attempt", 5678));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn unconfirmed_backup_survives_collection_and_verified_rollback_is_idempotent() {
        let directory = crate::settings::tests::directory("trial-rollback");
        fs::create_dir_all(&directory).unwrap();
        let manager = manager(&directory);
        let stage = directory.join(".FastShot-update-trial");
        fs::create_dir(&stage).unwrap();
        write_stage_owner(&stage, &manager.target, &manager.pending_file).unwrap();
        let mut previous = executable();
        previous[2000] = 3;
        let candidate = executable();
        fs::write(&manager.target, &candidate).unwrap();
        fs::write(stage.join("previous.exe"), &previous).unwrap();
        let release = release("v99.0.0");
        let mut trial = Trial {
            target: manager.target.clone(),
            previous_sha256: format!("{:x}", Sha256::digest(&previous)),
            candidate_sha256: format!("{:x}", Sha256::digest(&candidate)),
            previous_version: env!("CARGO_PKG_VERSION").into(),
            release: Some(release.clone()),
            nonce: "attempt".into(),
            state: TrialState::Pending,
        };
        write_json(&stage.join("trial.json"), &trial).unwrap();
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(stage.join("previous.exe").exists());
        fs::write(stage.join("previous.exe"), b"corrupt backup").unwrap();
        assert!(restore_previous(&stage, &mut trial).is_err());
        assert_eq!(fs::read(&manager.target).unwrap(), candidate);
        fs::write(stage.join("previous.exe"), &previous).unwrap();
        restore_previous(&stage, &mut trial).unwrap();
        assert_eq!(fs::read(&manager.target).unwrap(), previous);
        assert!(!stage.join("previous.exe").exists());
        restore_previous(&stage, &mut trial).unwrap();
        let status = rollback_status(&trial, Status::default());
        assert_eq!(status.phase, Phase::Error);
        assert!(status.download_blocked(&release));
        assert!(status.failed_update.unwrap().startup_failure);
        cleanup_cache(&manager.target, &manager.pending_file);
        assert!(!stage.exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn candidate_is_not_installed_if_the_recovery_record_cannot_be_saved() {
        let directory = crate::settings::tests::directory("trial-journal-error");
        fs::create_dir_all(&directory).unwrap();
        let target = directory.join("FastShot.exe");
        fs::write(&target, b"old app").unwrap();
        let candidate = executable();
        fs::write(directory.join("next.exe"), &candidate).unwrap();
        let job = Job {
            target: target.clone(),
            sha256: format!("{:x}", Sha256::digest(candidate)),
            parents: vec![1],
            reopen_settings: false,
            release: None,
        };
        assert!(install_staged(&directory, &job, |_| bail!("journal write failed")).is_err());
        assert_eq!(fs::read(target).unwrap(), b"old app");
        assert!(directory.join("next.exe").exists());
        fs::remove_dir_all(directory).unwrap();
    }
}
