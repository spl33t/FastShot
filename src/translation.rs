use anyhow::{Context, Result, bail};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{HSTRING, PCWSTR, w},
};

pub const LANGUAGES: &[(&str, &str)] = &[
    ("ru", "Русский"),
    ("en", "Английский"),
    ("de", "Немецкий"),
    ("fr", "Французский"),
    ("es", "Испанский"),
    ("it", "Итальянский"),
    ("pt", "Португальский"),
    ("uk", "Украинский"),
    ("pl", "Польский"),
    ("tr", "Турецкий"),
    ("zh-CN", "Китайский"),
    ("ja", "Японский"),
    ("ko", "Корейский"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub text: String,
    pub target: &'static str,
}

#[derive(Default)]
pub struct State {
    pub input: Option<Input>,
    pub busy: bool,
    pub result: Option<String>,
    pub error: Option<String>,
    pub request: u64,
}

impl State {
    pub fn sync(&mut self, input: Option<Input>) {
        if self.input != input {
            self.input = input;
            self.request += 1;
            self.busy = false;
            self.result = None;
            self.error = None;
        }
    }

    pub fn start(&mut self) -> Option<(u64, Input)> {
        if self.busy {
            return None;
        }
        let input = self.input.clone()?;
        self.request += 1;
        self.busy = true;
        self.result = None;
        self.error = None;
        Some((self.request, input))
    }

    pub fn finish(&mut self, request: u64, reply: Result<String, String>) {
        if self.request != request || !self.busy {
            return;
        }
        self.busy = false;
        match reply {
            Ok(text) => self.result = Some(text),
            Err(error) => self.error = Some(error),
        }
    }
}

fn request_url(input: &Input) -> Result<url::Url> {
    if input.text.trim().is_empty() {
        bail!("Нет текста для перевода.")
    }
    if !LANGUAGES.iter().any(|(code, _)| *code == input.target) {
        bail!("Выберите язык перевода.")
    }
    // This is the public Google Translate endpoint, not the paid Cloud API.
    // Keep requests explicit, bounded and do not retry rate limits automatically.
    let mut url = url::Url::parse("https://translate.googleapis.com/translate_a/t")?;
    url.query_pairs_mut().extend_pairs([
        ("client", "dict-chrome-ex"),
        ("sl", "auto"),
        ("tl", input.target),
        ("q", &input.text),
    ]);
    if input.text.chars().count() > 5000 || url.as_str().len() > 14000 {
        bail!("Слишком длинный текст для перевода. Выделите меньший фрагмент.")
    }
    Ok(url)
}

pub fn browser_url(input: &Input) -> String {
    let mut url = url::Url::parse("https://translate.google.com/").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("sl", "auto"),
        ("tl", input.target),
        ("text", &input.text),
        ("op", "translate"),
    ]);
    url.into()
}

fn parse_response(bytes: &[u8]) -> Result<String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).context(
        "Google Translate вернул неожиданный ответ. Попробуйте ещё раз или откройте сайт.",
    )?;
    let text = value
        .get(0)
        .and_then(|row| row.get(0))
        .and_then(serde_json::Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .context("Google Translate не вернул перевод. Попробуйте ещё раз или откройте сайт.")?;
    Ok(text.into())
}

struct Handle(*mut std::ffi::c_void);
impl Handle {
    fn new(raw: *mut std::ffi::c_void) -> Result<Self> {
        if raw.is_null() {
            return Err(windows::core::Error::from_win32().into());
        }
        Ok(Self(raw))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

pub fn translate(input: &Input) -> Result<String> {
    let url = request_url(input)?;
    let response = fetch(&url).context("Не удалось получить перевод Google Translate")?;
    parse_response(&response)
}

fn fetch(url: &url::Url) -> Result<Vec<u8>> {
    unsafe {
        let session = Handle::new(WinHttpOpen(
            &HSTRING::from(concat!("FastShot/", env!("CARGO_PKG_VERSION"))),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 12000)?;
        let connection = Handle::new(WinHttpConnect(
            session.0,
            w!("translate.googleapis.com"),
            443,
            0,
        ))?;
        let path = HSTRING::from(&url[url::Position::BeforePath..]);
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
        let mut status = 0_u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(std::ptr::from_mut(&mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )?;
        match status {
            200 => {}
            429 => bail!(
                "Google Translate временно ограничил запросы. Попробуйте позже или откройте сайт."
            ),
            _ => bail!(
                "Google Translate недоступен (HTTP {status}). Попробуйте позже или откройте сайт."
            ),
        }
        let mut response = Vec::new();
        loop {
            let mut buffer = [0_u8; 8192];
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
            if response.len() + read as usize > 256 * 1024 {
                bail!("Ответ Google Translate слишком большой.");
            }
            response.extend_from_slice(&buffer[..read as usize]);
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_preserve_unicode_newlines_and_url_characters_without_truncating() {
        let input = Input {
            text: "Привет & hello? + #\n日本語 👋".into(),
            target: "en",
        };
        let url = request_url(&input).unwrap();
        assert_eq!(url.host_str(), Some("translate.googleapis.com"));
        let pairs: std::collections::BTreeMap<_, _> = url.query_pairs().collect();
        assert_eq!(pairs["q"], input.text);
        assert_eq!(pairs["sl"], "auto");
        assert_eq!(pairs["tl"], "en");
        let browser = url::Url::parse(&browser_url(&input)).unwrap();
        assert_eq!(
            browser
                .query_pairs()
                .find(|(key, _)| key == "text")
                .unwrap()
                .1,
            input.text
        );
        assert!(
            request_url(&Input {
                text: " ".into(),
                ..input.clone()
            })
            .is_err()
        );
        assert!(
            request_url(&Input {
                text: "a".repeat(5001),
                ..input.clone()
            })
            .is_err()
        );
        assert!(
            request_url(&Input {
                text: "日".repeat(2000),
                ..input
            })
            .is_err()
        );
    }

    #[test]
    fn responses_decode_plain_text_and_reject_empty_or_changed_service_responses() {
        assert_eq!(
            parse_response(br#"[["Hello\nworld & \"friends\"","ru"]]"#).unwrap(),
            "Hello\nworld & \"friends\""
        );
        for invalid in [
            b"<html>captcha</html>".as_slice(),
            b"[]",
            b"[[null]]",
            b"[[\"\"]]",
            b"{}",
        ] {
            assert!(parse_response(invalid).is_err());
        }
    }

    #[test]
    fn changing_text_language_or_closing_discards_old_and_out_of_order_replies() {
        let first = Input {
            text: "Hello".into(),
            target: "ru",
        };
        let mut state = State::default();
        state.sync(Some(first.clone()));
        assert!(!state.busy); // OCR/selection alone never initiates a network request.
        let (old, _) = state.start().unwrap();
        assert!(state.start().is_none());
        state.sync(Some(Input {
            target: "de",
            ..first.clone()
        }));
        let (new, _) = state.start().unwrap();
        state.finish(old, Ok("Привет".into()));
        assert!(state.busy && state.result.is_none());
        state.finish(new, Err("offline".into()));
        assert_eq!(state.error.as_deref(), Some("offline"));
        let (retry, _) = state.start().unwrap();
        state.finish(retry, Ok("Hallo".into()));
        assert_eq!(state.result.as_deref(), Some("Hallo"));
        state.sync(Some(Input {
            text: "Bye".into(),
            ..first
        }));
        assert!(state.result.is_none());
        let (pending, _) = state.start().unwrap();
        state.sync(None);
        state.finish(pending, Ok("Late reply".into()));
        assert!(!state.busy && state.result.is_none());
    }
}
