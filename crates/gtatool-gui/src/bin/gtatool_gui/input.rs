//! Mouse, keyboard, focus and cursor shape: window messages handed to Dear ImGui.
use imgui::sys;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn key_of(vk: VIRTUAL_KEY, extended: bool) -> Option<u32> {
    use sys::*;
    let offset = |base: u32, from: VIRTUAL_KEY| base + u32::from(vk.0 - from.0);
    Some(match vk {
        VK_TAB => ImGuiKey_Tab,
        VK_LEFT => ImGuiKey_LeftArrow,
        VK_RIGHT => ImGuiKey_RightArrow,
        VK_UP => ImGuiKey_UpArrow,
        VK_DOWN => ImGuiKey_DownArrow,
        VK_PRIOR => ImGuiKey_PageUp,
        VK_NEXT => ImGuiKey_PageDown,
        VK_HOME => ImGuiKey_Home,
        VK_END => ImGuiKey_End,
        VK_INSERT => ImGuiKey_Insert,
        VK_DELETE => ImGuiKey_Delete,
        VK_BACK => ImGuiKey_Backspace,
        VK_SPACE => ImGuiKey_Space,
        VK_RETURN if extended => ImGuiKey_KeypadEnter,
        VK_RETURN => ImGuiKey_Enter,
        VK_ESCAPE => ImGuiKey_Escape,
        VK_OEM_7 => ImGuiKey_Apostrophe,
        VK_OEM_COMMA => ImGuiKey_Comma,
        VK_OEM_MINUS => ImGuiKey_Minus,
        VK_OEM_PERIOD => ImGuiKey_Period,
        VK_OEM_2 => ImGuiKey_Slash,
        VK_OEM_1 => ImGuiKey_Semicolon,
        VK_OEM_PLUS => ImGuiKey_Equal,
        VK_OEM_4 => ImGuiKey_LeftBracket,
        VK_OEM_5 => ImGuiKey_Backslash,
        VK_OEM_6 => ImGuiKey_RightBracket,
        VK_OEM_3 => ImGuiKey_GraveAccent,
        VK_DECIMAL => ImGuiKey_KeypadDecimal,
        VK_DIVIDE => ImGuiKey_KeypadDivide,
        VK_MULTIPLY => ImGuiKey_KeypadMultiply,
        VK_SUBTRACT => ImGuiKey_KeypadSubtract,
        VK_ADD => ImGuiKey_KeypadAdd,
        VK_SHIFT => ImGuiKey_LeftShift,
        VK_CONTROL if extended => ImGuiKey_RightCtrl,
        VK_CONTROL => ImGuiKey_LeftCtrl,
        VK_MENU if extended => ImGuiKey_RightAlt,
        VK_MENU => ImGuiKey_LeftAlt,
        _ => match vk.0 {
            0x30..=0x39 => offset(ImGuiKey_0, VK_0),
            0x41..=0x5A => offset(ImGuiKey_A, VK_A),
            n if (VK_NUMPAD0.0..=VK_NUMPAD9.0).contains(&n) => offset(ImGuiKey_Keypad0, VK_NUMPAD0),
            n if (VK_F1.0..=VK_F12.0).contains(&n) => offset(ImGuiKey_F1, VK_F1),
            _ => return None,
        },
    })
}

fn down(vk: VIRTUAL_KEY) -> bool {
    // Safety: reads the keyboard state of this thread.
    unsafe { GetKeyState(i32::from(vk.0)) < 0 }
}

/// Handles an input message. Returns the window procedure's result when nothing else should see the message.
pub fn handle(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    // Safety: the context outlives the window's messages once it exists; before that there is nothing to feed. The
    // event functions only append to ImGui's input queue, so they are fine while a frame is open (file dialogs).
    unsafe {
        if sys::igGetCurrentContext().is_null() {
            return None;
        }
        let io = sys::igGetIO();
        let point = || (f32::from(lparam.0 as u16 as i16), f32::from((lparam.0 >> 16) as u16 as i16));
        match message {
            WM_MOUSEMOVE => {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
                let (x, y) = point();
                sys::ImGuiIO_AddMousePosEvent(io, x, y);
            }
            // WM_MOUSELEAVE
            0x02A3 => sys::ImGuiIO_AddMousePosEvent(io, -f32::MAX, -f32::MAX),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => {
                let button = match message {
                    WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => 0,
                    WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => 1,
                    _ => 2,
                };
                if GetCapture().0.is_null() {
                    SetCapture(hwnd);
                }
                let (x, y) = point();
                sys::ImGuiIO_AddMousePosEvent(io, x, y);
                sys::ImGuiIO_AddMouseButtonEvent(io, button, true);
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                let button = match message {
                    WM_LBUTTONUP => 0,
                    WM_RBUTTONUP => 1,
                    _ => 2,
                };
                sys::ImGuiIO_AddMouseButtonEvent(io, button, false);
                if !down(VK_LBUTTON) && !down(VK_RBUTTON) && !down(VK_MBUTTON) && GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let steps = f32::from((wparam.0 >> 16) as u16 as i16) / WHEEL_DELTA as f32;
                if message == WM_MOUSEWHEEL {
                    sys::ImGuiIO_AddMouseWheelEvent(io, 0.0, steps);
                } else {
                    sys::ImGuiIO_AddMouseWheelEvent(io, -steps, 0.0);
                }
                let mut p = POINT::default();
                if GetCursorPos(&mut p).is_ok() && ScreenToClient(hwnd, &mut p).as_bool() {
                    sys::ImGuiIO_AddMousePosEvent(io, p.x as f32, p.y as f32);
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                let pressed = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
                sys::ImGuiIO_AddKeyEvent(io, sys::ImGuiMod_Ctrl as _, down(VK_CONTROL));
                sys::ImGuiIO_AddKeyEvent(io, sys::ImGuiMod_Shift as _, down(VK_SHIFT));
                sys::ImGuiIO_AddKeyEvent(io, sys::ImGuiMod_Alt as _, down(VK_MENU));
                sys::ImGuiIO_AddKeyEvent(io, sys::ImGuiMod_Super as _, down(VK_LWIN) || down(VK_RWIN));
                let extended = lparam.0 & (1 << 24) != 0;
                if let Some(key) = key_of(VIRTUAL_KEY(wparam.0 as u16), extended) {
                    sys::ImGuiIO_AddKeyEvent(io, key as _, pressed);
                }
            }
            WM_CHAR => sys::ImGuiIO_AddInputCharacterUTF16(io, wparam.0 as u16),
            WM_SETFOCUS => sys::ImGuiIO_AddFocusEvent(io, true),
            WM_KILLFOCUS => sys::ImGuiIO_AddFocusEvent(io, false),
            WM_SETCURSOR if (lparam.0 & 0xFFFF) as u32 == HTCLIENT => {
                update_cursor(hwnd);
                return Some(LRESULT(1));
            }
            _ => {}
        }
    }
    None
}

/// Shows the cursor ImGui wants while the pointer is over the client area.
pub fn update_cursor(hwnd: HWND) {
    // Safety: the context exists; the system cursors are shared resources.
    unsafe {
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_err() || WindowFromPoint(p) != hwnd {
            return;
        }
        let mut client = p;
        if !ScreenToClient(hwnd, &mut client).as_bool() || client.y < 0 || client.x < 0 {
            return;
        }
        let name = match sys::igGetMouseCursor() {
            sys::ImGuiMouseCursor_None => {
                SetCursor(None);
                return;
            }
            sys::ImGuiMouseCursor_TextInput => IDC_IBEAM,
            sys::ImGuiMouseCursor_ResizeAll => IDC_SIZEALL,
            sys::ImGuiMouseCursor_ResizeNS => IDC_SIZENS,
            sys::ImGuiMouseCursor_ResizeEW => IDC_SIZEWE,
            sys::ImGuiMouseCursor_ResizeNESW => IDC_SIZENESW,
            sys::ImGuiMouseCursor_ResizeNWSE => IDC_SIZENWSE,
            sys::ImGuiMouseCursor_Hand => IDC_HAND,
            sys::ImGuiMouseCursor_NotAllowed => IDC_NO,
            _ => IDC_ARROW,
        };
        if let Ok(cursor) = LoadCursorW(None, name) {
            SetCursor(Some(cursor));
        }
    }
}
