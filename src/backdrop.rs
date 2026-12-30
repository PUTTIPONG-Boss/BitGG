//! GLASS theme backdrop: Windows 11's acrylic (the blurred, see-through
//! material of the Start menu and flyouts) behind the whole window. The
//! window is created with per-pixel alpha, so wherever tgui leaves a pixel
//! partly transparent the blurred desktop shows through.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_AUTO, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWM_SYSTEMBACKDROP_TYPE,
};
use windows::Win32::UI::Controls::MARGINS;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

fn hwnd(w: &Window) -> Option<HWND> {
    match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Turn the acrylic backdrop on or off. Returns true when it is on; false on
/// Windows 10 and early Windows 11, which don't have it.
pub fn set_acrylic(w: &Window, on: bool) -> bool {
    let Some(h) = hwnd(w) else { return false };
    let kind: DWM_SYSTEMBACKDROP_TYPE = if on { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_AUTO };
    unsafe {
        let ok = DwmSetWindowAttribute(
            h,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &kind as *const _ as *const _,
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
        .is_ok();
        // the backdrop is drawn behind the frame; extend it over the client area
        // BitGG has no system title bar: grow the sheet up from the bottom
        // edge instead of using -1 (whole window), which would make DWM paint
        // its own caption buttons over the custom ones
        let m = if on && ok { 1 << 15 } else { 0 };
        let margins = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: m };
        let _ = DwmExtendFrameIntoClientArea(h, &margins);
        on && ok
    }
}
