//! Windows renderer for the port's version WebUI. No browser process or WebView.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    if let Err(e) = win::run() {
        if !std::env::args_os().any(|a| a == "--check") {
            win::report(&e.to_string());
        }
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod win {
    use std::{
        cell::{Cell, OnceCell},
        io,
        path::PathBuf,
        ptr::{null, null_mut},
    };
    use windows_sys::{
        core::w,
        Win32::{
            Foundation::*,
            Graphics::Gdi::*,
            System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
            UI::WindowsAndMessaging::*,
        },
    };
    use yandex_browser_port::webui_document::Document;
    thread_local! {
        static PAGE: OnceCell<Document> = const {OnceCell::new()};
        static OFFSET: Cell<i32> = const {Cell::new(0)};
        static LIMIT: Cell<i32> = const {Cell::new(0)};
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    pub fn report(s: &str) {
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(s).as_ptr(),
                w!("YaRust · chrome://version"),
                MB_ICONERROR,
            );
        }
    }
    fn find_pack() -> io::Result<PathBuf> {
        let selected = std::env::var_os("YANDEX_COMPAT_DIR").map(PathBuf::from);
        for version in ["26.11.2.1267", "26.11.3.960"] {
            let folders = ["ProgramFiles", "LOCALAPPDATA"]
                .into_iter()
                .filter_map(std::env::var_os)
                .map(|p| {
                    PathBuf::from(p)
                        .join("Yandex/YandexBrowser/Application")
                        .join(version)
                });
            for dir in selected
                .iter()
                .cloned()
                .chain(std::iter::once(
                    std::env::current_dir()?
                        .join("target/yb1267/Browser-bin")
                        .join(version),
                ))
                .chain(folders)
            {
                if selected.as_ref().is_some_and(|s| *s != dir) {
                    continue;
                }
                if dir.ends_with(version)
                    && dir.join("resources.pak").is_file()
                    && dir.join("Locales/ru.pak").is_file()
                {
                    return Ok(dir);
                }
            }
        }
        Err(io::Error::other("Укажите в YANDEX_COMPAT_DIR каталог 26.11.2.1267 или 26.11.3.960 с resources.pak и Locales/ru.pak."))
    }

    unsafe fn copy(hwnd: HWND, value: &str) -> bool {
        let text = wide(value);
        let mem = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if mem.is_null() {
            return false;
        }
        let p = GlobalLock(mem);
        if p.is_null() {
            GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), p.cast(), text.len());
        GlobalUnlock(mem);
        if OpenClipboard(hwnd) == 0 {
            GlobalFree(mem);
            return false;
        }
        let ok = EmptyClipboard() != 0 && !SetClipboardData(13, mem).is_null();
        CloseClipboard();
        if !ok {
            GlobalFree(mem);
        }
        ok
    }

    unsafe fn font(face: *const u16, size: i32, weight: i32) -> HFONT {
        CreateFontW(-size, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face)
    }

    unsafe fn paint(dc: HDC, area: RECT, page: &Document) -> i32 {
        let w = area.right;
        let h = area.bottom;
        FillRect(dc, &area, GetStockObject(WHITE_BRUSH).cast());
        SetBkMode(dc, TRANSPARENT as i32);
        let title = font(w!("Segoe UI"), 23, 600);
        let label = font(
            w!("Segoe UI"),
            15,
            if page.style.label_bold { 700 } else { 400 },
        );
        let mono = font(w!("Consolas"), 16, 400);
        let previous = SelectObject(dc, title);
        let width = page.style.width(w - 48);
        let left = (w - width) / 2;
        let mut heading = RECT {
            left,
            top: 17,
            right: w - 205,
            bottom: 56,
        };
        SetTextColor(dc, 0x242120);
        DrawTextW(
            dc,
            wide(&page.title).as_ptr(),
            -1,
            &mut heading,
            DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let top = 64 + page.style.top;
        let offset = OFFSET.get();
        let mut y = top - offset;
        let state = SaveDC(dc);
        IntersectClipRect(dc, 0, 64, w, h);
        let stacked = width < 620;
        let split = if stacked {
            left
        } else {
            left + width.min(750) / 3
        };
        let gap = page.style.gap;
        for row in &page.rows {
            let mut r = RECT {
                left,
                top: y,
                right: if stacked { w - left } else { split - gap },
                bottom: y + 24,
            };
            let align = if page.style.label_end && !stacked {
                DT_RIGHT
            } else {
                DT_LEFT
            };
            SetTextColor(dc, 0x494037);
            SelectObject(dc, label);
            DrawTextW(
                dc,
                wide(&row.label).as_ptr(),
                -1,
                &mut r,
                DT_NOPREFIX | DT_SINGLELINE | align | DT_END_ELLIPSIS,
            );
            if stacked {
                y += 24;
            }
            let x = if stacked { left } else { split };
            let right = (w - left).min(x + page.style.max_value);
            let mut value = RECT {
                left: x,
                top: y,
                right,
                bottom: y,
            };
            let flags = DT_NOPREFIX | DT_WORDBREAK | DT_EDITCONTROL;
            let text = wide(&row.value);
            SelectObject(dc, mono);
            SetTextColor(dc, 0x242120);
            DrawTextW(dc, text.as_ptr(), -1, &mut value, flags | DT_CALCRECT);
            value.right = right;
            value.bottom = value.bottom.max(y + 22);
            DrawTextW(dc, text.as_ptr(), -1, &mut value, flags);
            y = value.bottom + 16;
        }
        RestoreDC(dc, state);
        SelectObject(dc, previous);
        for f in [title, label, mono] {
            DeleteObject(f);
        }
        LIMIT.set((y + offset + 20 - h).max(0));
        y + offset - top
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_CREATE => {
                let btn = CreateWindowExW(
                    0,
                    w!("BUTTON"),
                    w!("Копировать версию"),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                    0,
                    0,
                    168,
                    34,
                    hwnd,
                    1usize as HMENU,
                    GetModuleHandleW(null()),
                    null(),
                );
                if btn.is_null() {
                    return -1;
                }
                SendMessageW(
                    btn,
                    WM_SETFONT,
                    GetStockObject(DEFAULT_GUI_FONT) as usize,
                    1,
                );
                0
            }
            WM_COMMAND if wp == 1 => {
                let ok = PAGE.with(|v| v.get().is_some_and(|p| copy(hwnd, &p.copy_text)));
                SetWindowTextW(
                    GetDlgItem(hwnd, 1),
                    if ok {
                        w!("Скопировано")
                    } else {
                        w!("Повторить")
                    },
                );
                SetTimer(hwnd, 1, 1600, None);
                0
            }
            WM_TIMER if wp == 1 => {
                KillTimer(hwnd, 1);
                SetWindowTextW(GetDlgItem(hwnd, 1), w!("Копировать версию"));
                0
            }
            WM_SIZE => {
                MoveWindow(
                    GetDlgItem(hwnd, 1),
                    ((lp & 65535) as i32 - 192).max(0),
                    16,
                    168,
                    34,
                    1,
                );
                OFFSET.set(0);
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_MOUSEWHEEL => {
                let delta = (wp >> 16) as i16 as i32;
                OFFSET.set((OFFSET.get() - delta / 2).clamp(0, LIMIT.get()));
                InvalidateRect(hwnd, null(), 0);
                0
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut area = std::mem::zeroed();
                GetClientRect(hwnd, &mut area);
                PAGE.with(|v| {
                    if let Some(page) = v.get() {
                        paint(dc, area, page);
                    }
                });
                EndPaint(hwnd, &ps);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    // Render to a real GDI bitmap without showing a window or touching the clipboard.
    unsafe fn check(hwnd: HWND) -> bool {
        let screen = GetDC(hwnd);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, 1024, 800);
        ReleaseDC(hwnd, screen);
        let old = SelectObject(dc, bitmap);
        let mut ok = !old.is_null();
        for right in [480, 1024] {
            let height = PAGE.with(|v| {
                paint(
                    dc,
                    RECT {
                        left: 0,
                        top: 0,
                        right,
                        bottom: 800,
                    },
                    v.get().unwrap(),
                )
            });
            let mut ink = 0;
            for y in (82..300).step_by(4) {
                for x in (20..right - 20).step_by(5) {
                    if GetPixel(dc, x, y) < 0xeeeeee {
                        ink += 1;
                    }
                }
            }
            ok &= height >= 120 && ink > 25;
        }
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ok
    }

    pub fn run() -> io::Result<()> {
        let page = Document::version(&find_pack()?)?;
        PAGE.with(|v| v.set(page)).unwrap();
        unsafe {
            SetProcessDPIAware();
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: w!("YaRust.Version"),
                ..std::mem::zeroed()
            };
            if RegisterClassW(&class) == 0 {
                return Err(io::Error::last_os_error());
            }
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                w!("YaRust   ·   chrome://version   ·   Тест переноса"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                980,
                660,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            if std::env::args_os().any(|a| a == "--check") {
                let success = check(hwnd);
                DestroyWindow(hwnd);
                return if success {
                    Ok(())
                } else {
                    Err(io::Error::other("GDI paint check failed"))
                };
            }
            ShowWindow(hwnd, SW_SHOW);
            let mut msg = std::mem::zeroed();
            loop {
                match GetMessageW(&mut msg, null_mut(), 0, 0) {
                    -1 => return Err(io::Error::last_os_error()),
                    0 => return Ok(()),
                    _ => {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
        }
    }
}
