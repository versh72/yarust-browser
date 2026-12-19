//! Rust | browser.dll | Windows x64 | Yandex 26.11.2.1267
use crate::pak::Pack;
use std::io::{self, Write};

#[cfg(all(windows, target_pointer_width = "64"))]
pub struct VersionPageProcess {
    executable: String,
    command_line: String,
    version: &'static str,
}

#[cfg(all(windows, target_pointer_width = "64"))]
impl VersionPageProcess {
    /// Resolve version-page labels through the active language pack, including aliases.
    pub fn write_localized_html<'a>(&self, resources: &Pack,
        locale: &crate::pak::LocalizedResources,
        mut page_value: impl FnMut(&str) -> Option<&'a str>, output: &mut impl Write,
    ) -> io::Result<()> {
        const LABELS: [(&str, u16); 11] = [
            ("revision", 32440), ("os_name", 32441), ("user_agent_name", 32443),
            ("command_line_name", 32444), ("copy_label", 32448),
            ("executable_path_name", 32450), ("profile_path_name", 32451),
            ("variations_source_name", 32454), ("variations_seed_name", 32455),
            ("variations_cmd_name", 32456), ("variations_name", 32453),
        ];
        let mut translation = String::new();
        render_template(resources, output, |key, output| {
            if let Some(&(_, id)) = LABELS.iter().find(|&&(name, _)| name == key) {
                if locale.read_string(id, &mut translation)? {
                    return write_escaped(&translation, output);
                }
            } else if let Some(value) = self.process_value(key).or_else(|| page_value(key)) {
                return write_escaped(value, output);
            }
            Err(io::Error::new(io::ErrorKind::NotFound, key.to_owned()))
        })
    }

    pub fn current() -> io::Result<Self> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCommandLineW() -> *const u16;
        }
        // Windows owns the NUL-terminated command line for the process lifetime.
        let ptr = unsafe { GetCommandLineW() };
        if ptr.is_null() {
            return Err(io::Error::other("missing process command line"));
        }
        let mut len = 0;
        while unsafe { *ptr.add(len) } != 0 {
            len += 1;
        }
        Ok(Self {
            version: crate::install_details::BROWSER_VERSION.to_str().map_err(io::Error::other)?,
            executable: std::env::current_exe()?.to_string_lossy().into_owned(),
            command_line: String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(ptr, len) }),
        })
    }

    pub(crate) fn for_pack(mut self, dir: &std::path::Path) -> Self {
        if dir.ends_with("26.11.3.960") {
            self.version = "26.11.3.960";
        }
        self
    }

    pub fn write_html<'a>(&'a self, resources: &Pack,
        mut page_value: impl FnMut(&str) -> Option<&'a str>, output: &mut impl Write,
    ) -> io::Result<()> {
        write_version_html(resources, |key| self.process_value(key).or_else(|| page_value(key)), output)
    }

    fn process_value(&self, key: &str) -> Option<&str> {
        match key {
            "version" => Some(self.version),
            "js_version" => Some(crate::snapshot::V8_VERSION),
            "executable_path" => Some(&self.executable),
            "command_line" => Some(&self.command_line),
            _ => None,
        }
    }
}

/// Render the installed about_version.html using values supplied by the page controller.
pub fn write_version_html<'a>(
    resources: &Pack,
    mut value: impl FnMut(&str) -> Option<&'a str>,
    output: &mut impl Write,
) -> io::Result<()> {
    render_template(resources, output, |key, output| {
        let text = value(key).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, key.to_owned()))?;
        write_escaped(text, output)
    })
}

fn render_template<W: Write>(
    resources: &Pack, output: &mut W,
    mut write_value: impl FnMut(&str, &mut W) -> io::Result<()>,
) -> io::Result<()> {
    let mut template = Vec::new();
    resources.copy_internal_page("version", "/", &mut template)?
        .ok_or(io::ErrorKind::NotFound)?;
    let mut rest = std::str::from_utf8(&template).map_err(io::Error::other)?;
    while let Some((literal, marker)) = rest.split_once("$i18n{") {
        output.write_all(literal.as_bytes())?;
        let (key, tail) = marker.split_once('}').ok_or(io::ErrorKind::InvalidData)?;
        write_value(key, output)?;
        rest = tail;
    }
    output.write_all(rest.as_bytes())
}

fn write_escaped(text: &str, output: &mut impl Write) -> io::Result<()> {
    let mut start = 0;
    for (index, byte) in text.bytes().enumerate() {
        let entity: &[u8] = match byte {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&quot;",
            39 => b"&#39;",
            _ => continue,
        };
        output.write_all(&text.as_bytes()[start..index])?;
        output.write_all(entity)?;
        start = index + 1;
    }
    output.write_all(&text.as_bytes()[start..])
}
