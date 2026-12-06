//! Printing through the standard Windows print dialog.

/// Result of a print request.
#[allow(dead_code)]
pub enum PrintOutcome {
    Printed,
    Cancelled,
    /// Navigateur : la fenêtre d'impression a été ouverte (le résultat n'est pas connu).
    #[allow(dead_code)]
    Opened,
}

#[cfg(windows)]
pub fn print_image(
    owner: isize,
    w: usize,
    h: usize,
    rgba: &[[u8; 4]],
    landscape: bool,
) -> Result<PrintOutcome, String> {
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Storage::Xps::*;
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows_sys::Win32::UI::Controls::Dialogs::*;

    // GDI wants BGRA.
    let mut bgra = Vec::with_capacity(w * h * 4);
    for p in rgba {
        bgra.extend_from_slice(&[p[2], p[1], p[0], 255]);
    }

    unsafe {
        let mut pd: PRINTDLGW = std::mem::zeroed();
        pd.lStructSize = size_of::<PRINTDLGW>() as u32;
        pd.hwndOwner = owner as _;
        // 1) Ask for the default printer's settings so the page orientation can be preset.
        pd.Flags = PD_RETURNDEFAULT;
        if PrintDlgW(&mut pd) != 0 && !pd.hDevMode.is_null() {
            let dm = GlobalLock(pd.hDevMode) as *mut DEVMODEW;
            if !dm.is_null() {
                (*dm).dmFields |= DM_ORIENTATION;
                (*dm).Anonymous1.Anonymous1.dmOrientation =
                    if landscape { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT } as i16;
                GlobalUnlock(pd.hDevMode);
            }
        } else {
            let err = CommDlgExtendedError();
            if err == PDERR_NODEFAULTPRN {
                return Err("Aucune imprimante n'est installée sur cet ordinateur.".into());
            }
        }

        // 2) Show the print dialog.
        pd.Flags = PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS | PD_USEDEVMODECOPIESANDCOLLATE;
        pd.nCopies = 1;
        let ok = PrintDlgW(&mut pd);
        let free = |pd: &PRINTDLGW| {
            if !pd.hDevMode.is_null() {
                GlobalFree(pd.hDevMode);
            }
            if !pd.hDevNames.is_null() {
                GlobalFree(pd.hDevNames);
            }
        };
        if ok == 0 {
            let err = CommDlgExtendedError();
            free(&pd);
            if err == 0 {
                return Ok(PrintOutcome::Cancelled);
            }
            if err == PDERR_NODEFAULTPRN {
                return Err("Aucune imprimante n'est installée sur cet ordinateur.".into());
            }
            return Err(format!("La fenêtre d'impression a échoué (code {err:#x})."));
        }
        let hdc = pd.hDC;
        if hdc.is_null() {
            free(&pd);
            return Err("L'imprimante n'a pas pu être ouverte.".into());
        }

        let name: Vec<u16> = "Dessin\0".encode_utf16().collect();
        let di = DOCINFOW {
            cbSize: size_of::<DOCINFOW>() as i32,
            lpszDocName: name.as_ptr(),
            lpszOutput: std::ptr::null(),
            lpszDatatype: std::ptr::null(),
            fwType: 0,
        };
        let mut result = Ok(PrintOutcome::Printed);
        if StartDocW(hdc, &di) <= 0 {
            result = Err("L'impression n'a pas pu démarrer.".into());
        } else {
            StartPage(hdc);
            let pw = GetDeviceCaps(hdc, HORZRES as _);
            let ph = GetDeviceCaps(hdc, VERTRES as _);
            let scale = (pw as f64 / w as f64).min(ph as f64 / h as f64);
            let dw = (w as f64 * scale) as i32;
            let dh = (h as f64 * scale) as i32;
            let dx = (pw - dw) / 2;
            let dy = (ph - dh) / 2;
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w as i32;
            bmi.bmiHeader.biHeight = -(h as i32); // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;
            SetStretchBltMode(hdc, HALFTONE);
            SetBrushOrgEx(hdc, 0, 0, std::ptr::null_mut());
            let lines = StretchDIBits(
                hdc,
                dx,
                dy,
                dw,
                dh,
                0,
                0,
                w as i32,
                h as i32,
                bgra.as_ptr() as *const _,
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            if lines == 0 {
                result = Err("L'imprimante a refusé l'image.".into());
            }
            EndPage(hdc);
            EndDoc(hdc);
        }
        DeleteDC(hdc);
        free(&pd);
        result
    }
}

#[cfg(all(not(windows), not(target_arch = "wasm32")))]
pub fn print_image(
    _owner: isize,
    _w: usize,
    _h: usize,
    _rgba: &[[u8; 4]],
    _landscape: bool,
) -> Result<PrintOutcome, String> {
    Err("L'impression n'est disponible que sous Windows.".into())
}

/// Navigateur : le dessin est converti en image PNG, placée dans une page A4
/// invisible, puis la fenêtre d'impression du navigateur est ouverte.
#[cfg(target_arch = "wasm32")]
pub fn print_image(
    _owner: isize,
    w: usize,
    h: usize,
    rgba: &[[u8; 4]],
    landscape: bool,
) -> Result<PrintOutcome, String> {
    use wasm_bindgen::{Clamped, JsCast};
    use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlIFrameElement, ImageData};

    let indispo = || "L'impression n'est pas disponible dans ce navigateur.".to_string();

    let window = web_sys::window().ok_or_else(indispo)?;
    let document = window.document().ok_or_else(indispo)?;
    let body = document.body().ok_or_else(indispo)?;

    // 1) Dessin -> image PNG (data URL) grâce à un <canvas> hors écran.
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(|_| indispo())?
        .dyn_into()
        .map_err(|_| indispo())?;
    canvas.set_width(w as u32);
    canvas.set_height(h as u32);
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(|_| indispo())?
        .ok_or_else(indispo)?
        .dyn_into()
        .map_err(|_| indispo())?;
    let bytes: Vec<u8> = rgba.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    let data = ImageData::new_with_u8_clamped_array_and_sh(Clamped(&bytes), w as u32, h as u32)
        .map_err(|_| indispo())?;
    ctx.put_image_data(&data, 0.0, 0.0).map_err(|_| indispo())?;
    let url = canvas.to_data_url_with_type("image/png").map_err(|_| indispo())?;

    // 2) Page A4 invisible qui contient l'image, puis impression.
    if let Some(old) = document.get_element_by_id("atelier-impression") {
        old.remove();
    }
    let orient = if landscape { "landscape" } else { "portrait" };
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Dessin</title><style>\
         @page{{size:A4 {orient};margin:0}}\
         html,body{{margin:0;height:100%;background:#fff}}\
         img{{display:block;width:100%;height:100%;object-fit:contain}}\
         </style></head><body><img src=\"{url}\"></body></html>"
    );
    let iframe: HtmlIFrameElement = document
        .create_element("iframe")
        .map_err(|_| indispo())?
        .dyn_into()
        .map_err(|_| indispo())?;
    iframe.set_id("atelier-impression");
    iframe
        .style()
        .set_css_text("position:fixed;right:0;bottom:0;width:0;height:0;border:0;visibility:hidden");
    let frame = iframe.clone();
    let on_load = wasm_bindgen::closure::Closure::once(move || {
        if let Some(win) = frame.content_window() {
            let _ = win.focus();
            let _ = win.print();
        }
    });
    iframe.set_onload(Some(on_load.as_ref().unchecked_ref()));
    on_load.forget();
    iframe.set_srcdoc(&html);
    body.append_child(&iframe).map_err(|_| indispo())?;
    Ok(PrintOutcome::Opened)
}
