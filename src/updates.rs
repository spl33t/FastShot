use crate::settings::Settings;
use anyhow::{Context, Result, bail};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use velopack::{UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset, sources::GithubSource};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::Threading::CreateMutexW,
    },
    core::HSTRING,
};

pub const REPOSITORY_URL: &str = "https://github.com/spl33t/FastShot";
pub const RELEASES_URL: &str = "https://github.com/spl33t/FastShot/releases";

pub fn installed_notes() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join("RELEASE_NOTES.md")))
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_else(|| {
            "Описание установленной версии доступно на странице релизов GitHub.".into()
        })
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
}
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(30 * 60);
const ACTIVE_POLL_INTERVAL: Duration = Duration::from_millis(500);
const MAX_DOWNLOAD_FAILURES: u8 = 3;
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Release {
    pub tag_name: String,
    asset: VelopackAsset,
}

impl Release {
    fn new(asset: VelopackAsset) -> Self {
        Self {
            tag_name: format!("v{}", asset.Version),
            asset,
        }
    }

    pub fn is_newer(&self) -> bool {
        Version::parse(&self.asset.Version).is_ok_and(|version| {
            version.pre.is_empty()
                && version
                    .cmp_precedence(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap())
                    .is_gt()
        })
    }

    pub fn notes(&self) -> String {
        let notes = self
            .asset
            .NotesMarkdown
            .split("<!-- fastshot-actions-build:start -->")
            .next()
            .unwrap_or_default()
            .trim();
        if notes.is_empty() {
            "Автор пока не добавил описание изменений к этому релизу.".into()
        } else {
            notes.replace("\r\n", "\n").replace('\n', "\r\n")
        }
    }

    fn retry_key(&self) -> String {
        format!(
            "{}:{}:{}",
            self.asset.Version, self.asset.FileName, self.asset.SHA256
        )
    }

    fn validate(&self, package_id: &str) -> Result<()> {
        let mut components = Path::new(&self.asset.FileName).components();
        if self.asset.PackageId != package_id
            || self.asset.Type != "Full"
            || !matches!(components.next(), Some(Component::Normal(_)))
            || components.next().is_some()
            || !self.asset.FileName.ends_with(".nupkg")
            || self.asset.SHA256.len() != 64
            || !self
                .asset
                .SHA256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
            || self.asset.Size == 0
            || self.asset.Size > 512 * 1024 * 1024
            || !self.is_newer()
        {
            bail!("Недопустимый пакет обновления FastShot");
        }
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
    pub installed: bool,
    pub checked_at: Option<u64>,
    pub installed_version: Option<String>,
    failed_update: Option<FailedUpdate>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct FailedUpdate {
    key: String,
    count: u8,
}

impl Status {
    pub fn load() -> Result<Self> {
        Self::load_from(&status_path()?)
    }

    fn load_from(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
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

    fn download_blocked(&self, release: &Release) -> bool {
        self.failed_update.as_ref().is_some_and(|failure| {
            failure.key == release.retry_key() && failure.count >= MAX_DOWNLOAD_FAILURES
        })
    }

    fn record_download_failure(&mut self) {
        if let Some(release) = &self.release {
            let key = release.retry_key();
            let count = self
                .failed_update
                .as_ref()
                .filter(|failure| failure.key == key)
                .map_or(1, |failure| failure.count.saturating_add(1));
            self.failed_update = Some(FailedUpdate { key, count });
        }
    }
}

fn status_path() -> Result<PathBuf> {
    Ok(Settings::path()?.with_file_name("update-status.json"))
}

fn write_status(path: &Path, status: &Status) -> Result<()> {
    let parent = path.parent().context("Нет папки состояния обновлений")?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(
        "update-status-{}-{}.tmp",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(&serde_json::to_vec(status)?)?;
        file.sync_all()?;
        drop(file);
        unsafe {
            MoveFileExW(
                &HSTRING::from(temporary.as_os_str()),
                &HSTRING::from(path.as_os_str()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

struct UpdateLock(HANDLE);
impl Drop for UpdateLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Clone)]
struct Client {
    manager: UpdateManager,
    packages: PathBuf,
}

impl Client {
    fn installed() -> Result<Option<Self>> {
        let locator = match crate::installation::locator() {
            Ok(locator) => locator,
            Err(velopack::Error::NotInstalled(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if locator.get_is_portable() {
            return Ok(None);
        }
        // A local feed is available only with an isolated configuration for the visible test suite.
        let source: Box<dyn velopack::sources::UpdateSource> =
            if std::env::var_os("FASTSHOT_CONFIG_DIR").is_some()
                && let Some(path) = std::env::var_os("FASTSHOT_TEST_UPDATE_SOURCE")
            {
                Box::new(velopack::sources::FileSource::new(PathBuf::from(path)))
            } else {
                Box::new(GithubSource::new(REPOSITORY_URL, None, false))
            };
        let manager = UpdateManager::new_boxed(source, None, None)?;
        Ok(Some(Self {
            manager,
            packages: locator.get_packages_dir(),
        }))
    }

    fn verify(&self, release: &Release) -> Result<()> {
        release.validate(&self.manager.get_app_id())?;
        let mut file = fs::File::open(self.packages.join(&release.asset.FileName))?;
        if file.metadata()?.len() != release.asset.Size {
            bail!("Изменился размер пакета обновления");
        }
        let mut digest = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        if !format!("{:x}", digest.finalize()).eq_ignore_ascii_case(&release.asset.SHA256) {
            bail!("Не совпадает SHA-256 пакета обновления. Скачайте обновление заново.");
        }
        Ok(())
    }
}

enum Reply {
    Checked(Result<Option<Box<UpdateInfo>>, String>),
    Downloaded(Result<Box<UpdateInfo>, String>),
}

pub struct Manager {
    pub status: Status,
    _lock: Option<UpdateLock>,
    client: Option<Client>,
    status_file: PathBuf,
    sender: mpsc::Sender<Reply>,
    receiver: mpsc::Receiver<Reply>,
    progress_sender: mpsc::Sender<i16>,
    progress_receiver: mpsc::Receiver<i16>,
    next_auto: Instant,
    automatic: bool,
    update: Option<Box<UpdateInfo>>,
    pending: Option<Release>,
    install_requested: bool,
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
        let lock = UpdateLock(handle);
        if already_exists {
            return Ok(None);
        }
        Ok(Some(Self::open(
            Some(lock),
            Client::installed()?,
            status_path()?,
        )?))
    }

    fn open(
        lock: Option<UpdateLock>,
        client: Option<Client>,
        status_file: PathBuf,
    ) -> Result<Self> {
        let mut status = Status::load_from(&status_file).unwrap_or_default();
        status.installed = client.is_some();
        status.installed_version = Some(env!("CARGO_PKG_VERSION").into());
        let pending = client
            .as_ref()
            .and_then(|client| client.manager.get_update_pending_restart())
            .map(|asset| {
                // Keep the trusted download hash across launches; never replace it with a hash of modified bytes.
                status
                    .release
                    .as_ref()
                    .filter(|release| {
                        release.asset.FileName == asset.FileName
                            && release.asset.Version == asset.Version
                    })
                    .cloned()
                    .unwrap_or_else(|| Release::new(asset))
            });
        status.phase = Phase::Idle;
        status.message = if client.is_some() {
            "Нажмите «Проверить обновления»"
        } else {
            "Обновления доступны после установки FastShot через FastShot-Setup.exe."
        }
        .into();
        let (sender, receiver) = mpsc::channel();
        let (progress_sender, progress_receiver) = mpsc::channel();
        let mut manager = Self {
            status,
            _lock: lock,
            client,
            status_file,
            sender,
            receiver,
            progress_sender,
            progress_receiver,
            next_auto: Instant::now(),
            automatic: false,
            update: None,
            pending: None,
            install_requested: false,
        };
        if let Some(pending) = pending {
            manager.status.release = Some(pending.clone());
            match manager.client.as_ref().unwrap().verify(&pending) {
                Ok(()) => {
                    manager.pending = Some(pending);
                    manager.pending_status();
                }
                Err(error) => {
                    manager.fail_download(format!("Скачанное обновление отменено: {error:#}"))
                }
            }
        }
        write_status(&manager.status_file, &manager.status)?;
        Ok(manager)
    }

    fn set_status(&mut self, phase: Phase, message: impl Into<String>) {
        self.status.phase = phase;
        self.status.message = message.into();
        let _ = write_status(&self.status_file, &self.status);
    }

    fn pending_status(&mut self) {
        self.set_status(
            Phase::Ready,
            if self.install_requested {
                "Обновление готово. Ожидаем завершения захвата…"
            } else {
                "Обновление скачано. Для установки сейчас нажмите кнопку перезапуска."
            },
        );
    }

    pub fn check(&mut self, automatic: bool) {
        if self.status.busy() {
            return;
        }
        let Some(client) = &self.client else {
            return;
        };
        let sdk = client.manager.clone();
        self.automatic = automatic;
        self.next_auto = Instant::now() + CHECK_INTERVAL;
        self.set_status(Phase::Checking, "Проверяем обновления на GitHub…");
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<_> {
                match sdk.check_for_updates()? {
                    UpdateCheck::UpdateAvailable(update) => {
                        let release = Release::new(update.TargetFullRelease.clone());
                        release.validate(&sdk.get_app_id())?;
                        Ok(Some(update))
                    }
                    _ => Ok(None),
                }
            })();
            let _ = sender.send(Reply::Checked(result.map_err(|error| format!("{error:#}"))));
        });
    }

    pub fn install(&mut self) -> bool {
        if self.pending.is_some() {
            self.install_requested = true;
            self.pending_status();
            return true;
        }
        if self.status.busy() || self.update.is_none() {
            return false;
        }
        self.install_requested = true;
        self.download();
        true
    }

    fn download(&mut self) {
        let Some(client) = &self.client else {
            return;
        };
        let Some(update) = self.update.clone() else {
            return;
        };
        let client = client.clone();
        let progress = self.progress_sender.clone();
        let sender = self.sender.clone();
        self.set_status(Phase::Downloading, "Скачиваем обновление…");
        std::thread::spawn(move || {
            let result = (|| -> Result<_> {
                let release = Release::new(update.TargetFullRelease.clone());
                release.validate(&client.manager.get_app_id())?;
                let path = client.packages.join(&release.asset.FileName);
                // The SDK reuses an existing full package without checking its hash.
                // Remove only the damaged package we are about to download again.
                if path.exists() && client.verify(&release).is_err() {
                    fs::remove_file(path)?;
                }
                client.manager.download_updates(&update, Some(progress))?;
                Ok(update)
            })()
            .map_err(|error| format!("{error:#}"));
            let _ = sender.send(Reply::Downloaded(result));
        });
    }

    pub fn poll_interval(&self, auto_update: bool) -> Duration {
        if self.install_requested
            || matches!(
                self.status.phase,
                Phase::Checking | Phase::Downloading | Phase::Installing
            )
        {
            ACTIVE_POLL_INTERVAL
        } else if self.client.is_some()
            && auto_update
            && automatic_updates_allowed()
            && self.pending.is_none()
        {
            self.next_auto
                .saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1))
        } else {
            CHECK_INTERVAL
        }
    }

    pub fn tick(&mut self, auto_update: bool) {
        let progress = self.progress_receiver.try_iter().last();
        if let Some(progress) = progress
            && self.status.phase == Phase::Downloading
        {
            self.set_status(
                Phase::Downloading,
                format!("Скачиваем обновление: {}%", progress.clamp(0, 100)),
            );
        }
        while let Ok(reply) = self.receiver.try_recv() {
            self.receive(reply, auto_update);
        }
        if auto_update
            && automatic_updates_allowed()
            && self.pending.is_none()
            && !self.status.busy()
            && self.client.is_some()
            && Instant::now() >= self.next_auto
        {
            self.check(true);
        }
    }

    fn receive(&mut self, reply: Reply, auto_update: bool) {
        match reply {
            Reply::Checked(Ok(update)) => {
                self.status.checked_at = Some(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs(),
                );
                self.update = update;
                if let Some(update) = &self.update {
                    let release = Release::new(update.TargetFullRelease.clone());
                    self.status.release = Some(release.clone());
                    self.set_status(
                        Phase::Idle,
                        format!("Доступна новая версия {}", release.tag_name),
                    );
                    if self.automatic && auto_update {
                        if self.status.download_blocked(&release) {
                            self.fail("Три попытки скачивания завершились ошибкой. Доступен ручной повтор.");
                        } else {
                            self.download();
                        }
                    }
                } else {
                    self.status.release = None;
                    self.set_status(Phase::Idle, "Установлена последняя версия");
                }
            }
            Reply::Downloaded(Ok(update)) => {
                let release = Release::new(update.TargetFullRelease.clone());
                match self
                    .client
                    .as_ref()
                    .context("FastShot не установлен")
                    .and_then(|client| client.verify(&release))
                {
                    Ok(()) => {
                        self.status.release = Some(release.clone());
                        self.status.failed_update = None;
                        self.pending = Some(release);
                        self.pending_status();
                    }
                    Err(error) => {
                        self.fail_download(format!("Проверка пакета не пройдена: {error:#}"))
                    }
                }
            }
            Reply::Checked(Err(error)) => self.fail(error),
            Reply::Downloaded(Err(error)) => self.fail_download(error),
        }
    }

    pub fn ready_for_manual_install(&self, capture_active: bool) -> bool {
        self.install_requested && self.pending.is_some() && !capture_active
    }

    pub fn apply_pending_on_startup(&mut self) -> Result<bool> {
        if self.pending.is_none() {
            return Ok(false);
        }
        self.launch(false)?;
        Ok(true)
    }

    pub fn launch_requested(&mut self, reopen_settings: bool) -> Result<()> {
        if !self.install_requested {
            bail!("Перезапуск не был запрошен пользователем");
        }
        self.launch(reopen_settings)
    }

    fn launch(&mut self, reopen_settings: bool) -> Result<()> {
        let client = self.client.as_ref().context("FastShot не установлен")?;
        let release = self.pending.clone().context("Обновление ещё не скачано")?;
        if let Err(error) = client.verify(&release) {
            self.pending = None;
            self.fail_download(format!("Проверка пакета не пройдена: {error:#}"));
            return Err(error);
        }
        let args = if reopen_settings {
            vec!["--show-settings"]
        } else {
            vec![]
        };
        // Let the tray release its hotkeys and close its children before Velopack replaces current/.
        client
            .manager
            .wait_exit_then_apply_updates(&release.asset, false, true, args)?;
        self.set_status(
            Phase::Installing,
            "Устанавливаем обновление. FastShot сейчас перезапустится…",
        );
        Ok(())
    }

    pub fn fail(&mut self, error: impl Into<String>) {
        self.install_requested = false;
        self.next_auto = Instant::now() + RETRY_INTERVAL;
        self.set_status(Phase::Error, error);
    }

    fn fail_download(&mut self, error: impl Into<String>) {
        self.status.record_download_failure();
        self.fail(error);
    }
}

pub fn automatic_updates_allowed() -> bool {
    !cfg!(debug_assertions) && std::env::var_os("FASTSHOT_CONFIG_DIR").is_none()
}

pub fn smoke_check() -> Result<()> {
    let client = Client::installed()?
        .context("Установите FastShot через FastShot-Setup.exe для проверки обновлений")?;
    match client.manager.check_for_updates()? {
        UpdateCheck::UpdateAvailable(update) => {
            Release::new(update.TargetFullRelease.clone())
                .validate(&client.manager.get_app_id())?;
            println!(
                "Velopack update available: {} (no download or installation)",
                update.TargetFullRelease.Version
            );
        }
        _ => println!("Velopack update feed: OK (no newer stable release)"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(path: &Path, notes: &str) {
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file(
            "FastShot.nuspec",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
        write!(zip, "<package><metadata><id>FastShot</id><version>99.0.0</version><mainExe>FastShot.exe</mainExe><releaseNotes>{notes}</releaseNotes></metadata></package>").unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn cached_packages_keep_the_download_hash_and_reject_tampering_before_handoff() {
        let directory = crate::settings::tests::directory("velopack-integrity");
        fs::create_dir_all(directory.join("current")).unwrap();
        fs::create_dir_all(directory.join("packages")).unwrap();
        fs::write(directory.join("Update.exe"), b"not executed by this test").unwrap();
        fs::write(directory.join("current/sq.version"), format!("<package><metadata><id>FastShot</id><version>{}</version><mainExe>FastShot.exe</mainExe></metadata></package>", env!("CARGO_PKG_VERSION"))).unwrap();
        let config = velopack::locator::create_config_from_root_dir(&directory);
        let sdk = UpdateManager::new(
            velopack::sources::FileSource::new(&directory),
            None,
            Some(config),
        )
        .unwrap();
        let client = Client {
            manager: sdk,
            packages: directory.join("packages"),
        };
        let mut candidate = release("99.0.0");
        let path = client.packages.join(&candidate.asset.FileName);
        package(&path, "aaaa");
        fs::copy(&path, directory.join(&candidate.asset.FileName)).unwrap();
        candidate.asset.Size = fs::metadata(&path).unwrap().len();
        candidate.asset.SHA256 = format!("{:x}", Sha256::digest(fs::read(&path).unwrap()));
        client.verify(&candidate).unwrap();
        let status_file = directory.join("status.json");
        let status = Status {
            release: Some(candidate.clone()),
            ..Default::default()
        };
        write_status(&status_file, &status).unwrap();
        let mut manager = Manager::open(None, Some(client.clone()), status_file.clone()).unwrap();
        assert_eq!(manager.status.phase, Phase::Ready);
        assert!(!manager.ready_for_manual_install(false));
        assert!(manager.install());
        package(&path, "bbbb");
        assert_eq!(fs::metadata(&path).unwrap().len(), candidate.asset.Size);
        assert!(manager.launch_requested(false).is_err());
        assert!(manager.pending.is_none());
        let mut reopened = Manager::open(None, Some(client), status_file).unwrap();
        assert_eq!(reopened.status.phase, Phase::Error);
        assert!(reopened.pending.is_none());
        assert_eq!(
            reopened.status.release.as_ref().unwrap().asset.SHA256,
            candidate.asset.SHA256
        );
        reopened.receive(
            Reply::Checked(Ok(Some(Box::new(UpdateInfo {
                TargetFullRelease: candidate.asset,
                ..Default::default()
            })))),
            false,
        );
        assert!(reopened.install());
        let deadline = Instant::now() + Duration::from_secs(3);
        while reopened.status.phase == Phase::Downloading && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            reopened.tick(false);
        }
        assert_eq!(reopened.status.phase, Phase::Ready);
        reopened
            .client
            .as_ref()
            .unwrap()
            .verify(reopened.pending.as_ref().unwrap())
            .unwrap();
        fs::remove_dir_all(directory).unwrap();
    }

    fn release(version: &str) -> Release {
        Release::new(VelopackAsset {
            PackageId: "FastShot".into(),
            Version: version.into(),
            Type: "Full".into(),
            FileName: format!("FastShot-{version}-full.nupkg"),
            SHA256: "a".repeat(64),
            Size: 100,
            ..Default::default()
        })
    }

    #[test]
    fn stable_releases_never_downgrade_or_accept_paths_outside_the_package_cache() {
        assert!(release("99.0.0").validate("FastShot").is_ok());
        for version in [
            "0.0.1",
            env!("CARGO_PKG_VERSION"),
            "99.0.0-beta.1",
            "broken",
        ] {
            assert!(release(version).validate("FastShot").is_err());
        }
        for name in [
            "../outside.nupkg",
            "C:\\outside.nupkg",
            "sub\\outside.nupkg",
            "FastShot.exe",
        ] {
            let mut candidate = release("99.0.0");
            candidate.asset.FileName = name.into();
            assert!(candidate.validate("FastShot").is_err());
        }
        let mut foreign = release("99.0.0");
        foreign.asset.PackageId = "AnotherApp".into();
        assert!(foreign.validate("FastShot").is_err());
    }

    #[test]
    fn background_downloads_and_capture_deferral_never_request_an_automatic_restart() {
        let directory = crate::settings::tests::directory("velopack-scheduling");
        let mut manager = Manager::open(None, None, directory.join("status.json")).unwrap();
        manager.pending = Some(release("99.0.0"));
        manager.pending_status();
        assert!(!manager.ready_for_manual_install(false));
        assert!(manager.launch_requested(false).is_err());
        assert_eq!(manager.poll_interval(false), CHECK_INTERVAL);
        assert!(manager.install());
        assert!(!manager.ready_for_manual_install(true));
        assert!(manager.ready_for_manual_install(false));
        assert_eq!(manager.poll_interval(false), ACTIVE_POLL_INTERVAL);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn disabling_automatic_updates_during_a_check_preserves_manual_install() {
        let directory = crate::settings::tests::directory("velopack-opt-out");
        let mut manager = Manager::open(None, None, directory.join("status.json")).unwrap();
        manager.automatic = true;
        let update = UpdateInfo {
            TargetFullRelease: release("99.0.0").asset,
            ..Default::default()
        };
        manager.receive(Reply::Checked(Ok(Some(Box::new(update)))), false);
        assert_eq!(manager.status.phase, Phase::Idle);
        assert!(manager.update.is_some());
        assert!(!manager.install_requested);
        assert!(manager.pending.is_none());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn retry_backoff_is_bound_to_the_package_and_survives_restart() {
        let directory = crate::settings::tests::directory("velopack-backoff");
        let path = directory.join("status.json");
        let mut manager = Manager::open(None, None, path.clone()).unwrap();
        let candidate = release("99.0.0");
        manager.status.release = Some(candidate.clone());
        for _ in 0..3 {
            manager.fail_download("Network unavailable");
        }
        let saved = Status::load_from(&path).unwrap();
        assert!(saved.download_blocked(&candidate));
        assert!(manager.next_auto > Instant::now());
        assert_eq!(saved.release.as_ref().unwrap().tag_name, "v99.0.0");
        let mut fixed = candidate;
        fixed.asset.SHA256 = "b".repeat(64);
        assert!(!saved.download_blocked(&fixed));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn notes_preserve_unicode_and_exclude_build_provenance() {
        let mut candidate = release("99.0.0");
        candidate.asset.NotesMarkdown =
            "Новое\nИсправления\n<!-- fastshot-actions-build:start -->\nbuild details".into();
        assert_eq!(candidate.notes(), "Новое\r\nИсправления");
    }
}
