use crate::settings::Settings;
use anyhow::{Context, Result, bail};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*,
        Networking::WinHttp::*,
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::Threading::{CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    },
    core::{HSTRING, PCWSTR, w},
};

const LATEST_URL: &str = "https://api.github.com/repos/spl33t/FastShot/releases/latest";
pub const RELEASES_URL: &str = "https://github.com/spl33t/FastShot/releases";
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(30 * 60);
const MAX_EXE_SIZE: usize = 128 * 1024 * 1024;
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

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
}

impl Status {
    pub fn load() -> Result<Self> {
        let path = status_path()?;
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
    automatic: bool,
    staged: Option<Staged>,
    status_file: PathBuf,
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
        let mut status = Status::load().unwrap_or_default();
        if status.phase != Phase::Error {
            status.phase = Phase::Idle;
            status.message =
                if status.installed_version.as_deref() == Some(env!("CARGO_PKG_VERSION")) {
                    format!("FastShot обновлён до v{}", env!("CARGO_PKG_VERSION"))
                } else {
                    "Нажмите «Проверить обновления»".into()
                };
        }
        status.save()?;
        let (sender, receiver) = mpsc::channel();
        Ok(Some(Self {
            status,
            _lock: lock,
            sender,
            receiver,
            next_auto: Instant::now(),
            automatic: false,
            staged: None,
            status_file: status_path()?,
        }))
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
        if self.status.phase == Phase::Ready && self.staged.is_some() {
            self.automatic = false;
            return true;
        }
        if self.status.busy() {
            return false;
        }
        let Some(release) = self.status.release.clone().filter(Release::is_newer) else {
            return false;
        };
        self.automatic = false;
        self.download(release);
        true
    }

    fn download(&mut self, release: Release) {
        self.set_status(
            Phase::Downloading,
            "Скачиваем обновление и проверяем SHA-256…",
        );
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = stage_release(&release).map_err(|error| format!("{error:#}"));
            // Dropping an undelivered Staged also removes its files.
            let _ = sender.send(Reply::Downloaded(result));
        });
    }

    pub fn tick(&mut self, auto_update: bool) {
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
                            self.download(release);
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
                Reply::Downloaded(Ok(staged)) => {
                    self.staged = Some(staged);
                    self.set_status(
                        Phase::Ready,
                        "Обновление готово. Ожидаем завершения захвата и закрытия настроек…",
                    );
                }
                Reply::Checked(Err(error)) | Reply::Downloaded(Err(error)) => self.fail(error),
            }
        }
        if self.automatic && !auto_update && self.staged.take().is_some() {
            self.set_status(
                Phase::Idle,
                "Автообновление отключено. Обновление можно установить вручную.",
            );
        }
        if auto_update && !self.status.busy() && Instant::now() >= self.next_auto {
            self.check(true);
        }
    }

    pub fn ready(&self, auto_update: bool, capture_active: bool, settings_open: bool) -> bool {
        self.staged.is_some()
            && !capture_active
            && (!self.automatic || (auto_update && !settings_open))
    }

    // Called only after captures are idle. The helper acknowledges that it opened
    // handles to all old processes before the UI is allowed to shut down.
    pub fn launch(&mut self, parents: Vec<u32>, reopen_settings: bool) -> Result<()> {
        let staged = self.staged.as_mut().context("Обновление ещё не скачано")?;
        let helper = staged.directory.join("helper.exe");
        fs::copy(std::env::current_exe()?, &helper)?;
        let job = Job {
            target: std::env::current_exe()?,
            sha256: staged.sha256.clone(),
            parents,
            reopen_settings,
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
        self.staged = None;
        self.next_auto = Instant::now() + RETRY_INTERVAL;
        self.set_status(Phase::Error, error);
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
    directory: PathBuf,
    sha256: String,
    keep: bool,
}
impl Drop for Staged {
    fn drop(&mut self) {
        if !self.keep {
            remove_stage_files(&self.directory);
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
    // Check write access before spending bandwidth; never request elevation.
    fs::create_dir(&directory).context("Нет доступа к папке программы. Переместите FastShot в папку с правом записи или обновите файл вручную.")?;
    let mut staged = Staged {
        directory,
        sha256: String::new(),
        keep: false,
    };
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
            remove_stage_files(&directory);
            return Ok(());
        }
    }
    let result = install_staged(&directory, &job);
    let mut status = Status::load().unwrap_or_default();
    status.phase = if result.is_ok() {
        Phase::Idle
    } else {
        Phase::Error
    };
    status.message = match &result {
        Ok(()) => "Обновление установлено".into(),
        Err(error) => format!("Обновление не установлено: {error:#}"),
    };
    if result.is_ok() {
        status.installed_version = status
            .release
            .as_ref()
            .map(|release| release.tag_name.trim_start_matches('v').to_owned());
    }
    let _ = status.save();
    if let Err(error) = restart(&job.target, &directory, job.reopen_settings) {
        // A failed launch restores the previous executable at the original path.
        if result.is_ok() {
            replace_file(&directory.join("previous.exe"), &job.target)?;
            status.phase = Phase::Error;
            status.message =
                format!("Новая версия не запустилась, восстановлена предыдущая: {error:#}");
            status.installed_version = None;
            let _ = status.save();
            restart(&job.target, &directory, job.reopen_settings)?;
        } else {
            return Err(error);
        }
    }
    Ok(())
}

fn install_staged(directory: &Path, job: &Job) -> Result<()> {
    let candidate = directory.join("next.exe");
    verify_executable(&fs::read(&candidate)?, &job.sha256)?;
    fs::copy(&job.target, directory.join("previous.exe"))
        .context("Не удалось сохранить прежнюю версию")?;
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

fn remove_stage_files(directory: &Path) {
    // No recursive deletion, and only files created by this updater are removed.
    for name in [
        "next.exe",
        "previous.exe",
        "helper.exe",
        "apply.json",
        "ready",
    ] {
        let _ = fs::remove_file(directory.join(name));
    }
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
        for _ in 0..40 {
            remove_stage_files(&directory);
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
        let (sender, receiver) = mpsc::channel();
        Manager {
            status: Status::default(),
            _lock: OsHandle(unsafe { CreateMutexW(None, false, PCWSTR::null()).unwrap() }),
            sender,
            receiver,
            next_auto: Instant::now() + CHECK_INTERVAL,
            automatic: false,
            staged: None,
            status_file: directory.join("status.json"),
        }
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
    fn opting_out_during_check_or_download_cancels_automatic_installation() {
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
        let staged = directory.join("staged");
        fs::create_dir(&staged).unwrap();
        fs::write(staged.join("next.exe"), b"fixture").unwrap();
        manager
            .sender
            .send(Reply::Downloaded(Ok(Staged {
                directory: staged.clone(),
                sha256: "unused".into(),
                keep: false,
            })))
            .ok()
            .unwrap();
        manager.tick(false);
        assert_eq!(manager.status.phase, Phase::Idle);
        assert!(!staged.exists());
        assert!(!manager.ready(false, false, false));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn manual_install_waits_for_capture_and_automatic_install_also_waits_for_settings() {
        let directory = crate::settings::tests::directory("update-idle");
        fs::create_dir_all(&directory).unwrap();
        let mut manager = manager(&directory);
        manager.staged = Some(Staged {
            directory: directory.join("stage"),
            sha256: "unused".into(),
            keep: false,
        });
        manager.status.phase = Phase::Ready;
        assert!(!manager.ready(false, true, true));
        assert!(manager.ready(false, false, true));
        manager.automatic = true;
        assert!(!manager.ready(true, true, false));
        assert!(!manager.ready(true, false, true));
        assert!(!manager.ready(false, false, false));
        assert!(manager.ready(true, false, false));
        assert!(manager.install());
        assert!(!manager.automatic);
        assert!(manager.ready(false, false, true));
        drop(manager);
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
        };
        validate_stage(&stage, &target).unwrap();
        assert!(validate_stage(&directory, &target).is_err());
        assert!(validate_stage(&stage, &directory.join("different").join("FastShot.exe")).is_err());
        assert!(install_staged(&stage, &job).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old executable");
        assert!(!stage.join("previous.exe").exists());
        job.sha256 = format!("{:x}", Sha256::digest(&bytes));
        install_staged(&stage, &job).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(
            fs::read(stage.join("previous.exe")).unwrap(),
            b"old executable"
        );
        assert!(!stage.join("next.exe").exists());
        fs::remove_dir_all(directory).unwrap();
    }
}
