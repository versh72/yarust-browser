//! Text and two-column layout for the version WebUI. No external URL fetches.
use scraper::{ElementRef, Html, Selector};
use std::io;

#[derive(Debug)]
pub struct Row {
    pub label: String,
    pub value: String,
}

#[derive(Debug)]
pub struct Document {
    pub title: String,
    pub rows: Vec<Row>,
    pub copy_text: String,
    pub style: TableStyle,
}

#[derive(Debug)]
pub struct TableStyle {
    width_percent: i32,
    min_width: i32,
    pub max_value: i32,
    pub gap: i32,
    pub top: i32,
    pub label_bold: bool,
    pub label_end: bool,
}

impl TableStyle {
    // Read just the simple class and ID rules used by about_version.css.
    fn parse(css: &str) -> Self {
        let property = |selector: &str, key: &str| {
            css.split('}')
                .filter_map(|block| {
                    let (name, body) = block.split_once('{')?;
                    if name.trim() != selector {
                        return None;
                    }
                    body.split(';')
                        .filter_map(|d| d.split_once(':'))
                        .filter(|(k, _)| k.trim() == key)
                        .map(|(_, v)| v.trim())
                        .next_back()
                })
                .next_back()
        };
        let measure = |s, k, unit: &str, default| {
            property(s, k)
                .and_then(|v| v.strip_suffix(unit))
                .and_then(|v| v.parse::<i32>().ok())
                .filter(|v| (0..=4096).contains(v))
                .unwrap_or(default)
        };
        Self {
            width_percent: measure("#outer", "width", "%", 100).min(100),
            min_width: measure("#outer", "min-width", "px", 0),
            max_value: measure(".version", "max-width", "px", 4096),
            gap: measure(".label", "padding-inline-end", "px", 0)
                + measure(".version", "padding-inline-start", "px", 0),
            top: measure("#outer", "margin-top", "px", 0)
                + measure("#inner", "padding-top", "px", 0),
            label_bold: property(".label", "font-weight") == Some("bold"),
            label_end: property(".label", "text-align") == Some("end"),
        }
    }

    pub fn width(&self, viewport: i32) -> i32 {
        let available = viewport.max(0);
        (available.saturating_mul(self.width_percent) / 100)
            .max(self.min_width)
            .min(available)
    }
}

fn hidden(e: ElementRef<'_>) -> bool {
    e.attr("hidden").is_some()
        || matches!(e.value().name(), "script" | "style" | "template" | "button")
        || e.attr("style").is_some_and(|s| {
            s.split(';').any(|p| {
                p.split_once(':').is_some_and(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("display")
                        && v.trim().eq_ignore_ascii_case("none")
                })
            })
        })
}

fn visible_text(e: ElementRef<'_>) -> String {
    let mut text = String::new();
    for n in e.descendants() {
        let Some(t) = n.value().as_text() else {
            continue;
        };
        if !n.ancestors().filter_map(ElementRef::wrap).any(hidden) {
            text.push_str(t);
        }
    }
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

impl Document {
    pub fn parse(html: &str, css: &str) -> io::Result<Self> {
        Self::from_dom(Html::parse_document(html), css)
    }

    fn from_dom(dom: Html, css: &str) -> io::Result<Self> {
        let text = |s| {
            dom.select(&Selector::parse(s).unwrap())
                .next()
                .map(visible_text)
                .unwrap_or_default()
        };
        let title = text("title");
        let copy_text = text("#copy-content");
        let mut rows = Vec::new();
        for tr in dom.select(&Selector::parse("#inner > tbody > tr, #inner > tr").unwrap()) {
            let mut cells = tr.child_elements().filter(|e| e.value().name() == "td");
            let (Some(first), Some(second)) = (cells.next(), cells.next()) else {
                continue;
            };
            let label = visible_text(first);
            let value = visible_text(second);
            if !label.is_empty() && !value.is_empty() {
                rows.push(Row { label, value });
            }
        }
        if rows.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing version rows",
            ));
        }
        Ok(Self {
            title,
            rows,
            copy_text,
            style: TableStyle::parse(css),
        })
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    pub fn version(dir: &std::path::Path) -> io::Result<Self> {
        use crate::{
            pak::{LocalizedResources, Pack},
            version_page::VersionPageProcess,
        };
        let pack = Pack::open(dir.join("resources.pak"))?;
        let locale = LocalizedResources::open(dir, "ru", None)?;
        let mut html = Vec::new();
        VersionPageProcess::current()?
            .for_pack(dir)
            .write_localized_html(
                &pack,
                &locale,
                |key| {
                    Some(match key {
                        "language" => "ru",
                        "textdirection" => "ltr",
                        "title" => "О версии",
                        "application_label" => "Яндекс Браузер",
                        "version_processor_variation" => "(64 бита)",
                        "logo_display_state" => "none",
                        "os_type" => "Windows",
                        "js_engine" => "V8",
                        _ => "",
                    })
                },
                &mut html,
            )?;
        let mut css = Vec::new();
        pack.copy_internal_page("version", "about_version.css", &mut css)?
            .ok_or(io::ErrorKind::NotFound)?;
        use crate::v8_generator::webui::{Argument, Handler};
        use windows_sys::{
            Wdk::System::SystemServices::RtlGetVersion,
            Win32::System::SystemInformation::OSVERSIONINFOW,
        };
        let mut dom = Html::parse_document(std::str::from_utf8(&html).map_err(io::Error::other)?);
        let mut script = Vec::new();
        pack.copy_internal_page("version", "about_version.js", &mut script)?
            .ok_or(io::ErrorKind::NotFound)?;
        let module = std::str::from_utf8(&script).map_err(io::Error::other)?;
        let mut os: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
        os.dwOSVersionInfoSize = std::mem::size_of_val(&os) as u32;
        if unsafe { RtlGetVersion(&mut os) } != 0 {
            return Err(io::Error::other("RtlGetVersion failed"));
        }
        let release = format!(
            "{}.{}.{}",
            os.dwMajorVersion, os.dwMinorVersion, os.dwBuildNumber
        );
        let exe = std::env::current_exe()?;
        let fields = [
            ("execPath", exe.to_str().unwrap_or_default()),
            ("profilePath", ""),
        ];
        for (name, arg) in [
            ("returnOsVersion", Argument::String(&release)),
            ("handlePathInfo", Argument::Object(&fields)),
        ] {
            Handler::from_module(module, name)
                .map_err(|e| io::Error::other(format!("{name}: {e:?}")))?
                .call(&mut dom, arg)
                .map_err(|e| io::Error::other(format!("{name}: {e:?}")))?;
        }
        let mut doc = Self::from_dom(dom, std::str::from_utf8(&css).map_err(io::Error::other)?)?;
        // Release the full pack and parsed DOM before the first paint.
        doc.rows.push(Row {
            label: "Пакет ресурсов".into(),
            value: dir
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        });
        Ok(doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_table() {
        let doc = Document::parse(
            r#"<title>A &amp; B</title><table id=inner>
        <tr hidden><td>ignored<td>hidden
        <tr><td>JS<td><span id=copy-content>V8&nbsp;1</span><button>copy</button><script>1</script>
        <tr><td>OS<td><span style="display: none">hidden</span> Windows &lt;x&gt;</table>"#,
            "#outer { width:60%; min-width:800px } .version {max-width:430px}",
        )
        .unwrap();
        assert_eq!(doc.title, "A & B");
        assert_eq!(doc.copy_text, "V8\u{a0}1");
        assert_eq!(doc.rows.len(), 2);
        assert_eq!(doc.rows[0].value, doc.copy_text);
        assert_eq!(doc.rows[1].value, "Windows <x>");
        assert_eq!(doc.style.width(600), 600);
        assert_eq!(doc.style.width(1000), 800);
        assert_eq!(doc.style.width(1500), 900);
    }

    #[cfg(all(windows, target_pointer_width = "64"))]
    #[test]
    #[ignore = "requires local resources.pak and Locales/ru.pak"]
    fn original_version_document() {
        let doc = Document::version(&crate::installed_dir()).unwrap();
        assert!(doc.copy_text.contains(
            crate::installed_dir()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
        ));
        assert!(doc
            .rows
            .iter()
            .any(|r| r.value.starts_with("Windows ") && r.value.contains('.')));
        assert!(doc
            .rows
            .iter()
            .any(|r| r.label == "JavaScript" && r.value.contains(crate::snapshot::V8_VERSION)));
        assert!(doc.rows.iter().any(|r| r.label == "Командная строка"));
        assert!(!doc.rows.iter().any(|r| r.value.contains("$i18n")));
        assert_eq!(
            (
                doc.style.width(1500),
                doc.style.gap,
                doc.style.top,
                doc.style.max_value
            ),
            (900, 10, 20, 430)
        );
        assert!(doc.style.label_bold && doc.style.label_end);
    }
}
