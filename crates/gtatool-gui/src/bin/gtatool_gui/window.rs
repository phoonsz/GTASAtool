//! The window, the main loop and the Platform the app runs on.
use crate::dialogs;
use crate::gpu_model::GpuModelRenderer;
use crate::input;
use crate::renderer::{self, ImguiRenderer};
use gtacore::model::mesh;
use gtacore::texture::{imageio, ImageRGBA};
use gtatool_gui::platform::{FileFilter, Platform};
use gtatool_gui::{clear_color, fonts, App};
use imgui::sys;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Instant;
use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::UpdateWindow;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

/// What window messages ask for. The window procedure only records it: it also runs while a file dialog is open in the
/// middle of a frame, when the app and the swap chain are busy.
#[derive(Default)]
struct Pending {
    drops: Vec<Vec<PathBuf>>,
    close: bool,
    resize: Option<(u32, u32)>,
}

thread_local! {
    static PENDING: RefCell<Pending> = RefCell::default();
}

pub fn fatal(message: &str) {
    // Safety: plain message box with valid strings.
    unsafe { MessageBoxW(None, &HSTRING::from(message), w!("GTASAtool"), MB_ICONERROR) };
}

struct WinPlatform {
    hwnd: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// Hardware model viewer; when it cannot draw, the app falls back to mesh::render_software.
    gpu: Option<GpuModelRenderer>,
}

impl Platform for WinPlatform {
    fn pick_open(&mut self, title: &str, filters: &[FileFilter]) -> Option<PathBuf> {
        dialogs::pick_open(self.hwnd, title, filters)
    }
    fn pick_open_many(&mut self, title: &str, filters: &[FileFilter]) -> Vec<PathBuf> {
        dialogs::pick_open_many(self.hwnd, title, filters)
    }
    fn pick_save(&mut self, title: &str, suggested: &str, filters: &[FileFilter], default_ext: &str) -> Option<PathBuf> {
        dialogs::pick_save(self.hwnd, title, suggested, filters, default_ext)
    }
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
        dialogs::pick_folder(self.hwnd, title)
    }
    fn create_texture(&mut self, image: &ImageRGBA) -> usize {
        renderer::create_texture(&self.device, &self.context, image)
    }
    fn destroy_texture(&mut self, id: usize) {
        renderer::destroy_texture(id);
    }
    fn render_model(
        &mut self,
        model_id: u64,
        model: &mesh::Model,
        options: &mesh::RenderOptions,
        textures: Option<&mesh::TextureSet>,
    ) -> usize {
        self.gpu.as_mut().map_or(0, |g| g.render(model_id, model, options, textures))
    }
    fn load_image(&mut self, file: &Path) -> std::result::Result<ImageRGBA, String> {
        imageio::load_rgba(file)
    }
    fn image_size(&mut self, file: &Path) -> Option<(u32, u32)> {
        imageio::read_size(file)
    }
    fn save_png(&mut self, file: &Path, image: &ImageRGBA) -> std::result::Result<(), String> {
        imageio::save_png(file, image)
    }
}

struct Device {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain,
    target: Option<ID3D11RenderTargetView>,
}

impl Device {
    fn new(hwnd: HWND) -> Result<Device> {
        let desc = DXGI_SWAP_CHAIN_DESC {
            BufferCount: 2,
            BufferDesc: DXGI_MODE_DESC { Format: DXGI_FORMAT_R8G8B8A8_UNORM, ..Default::default() },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            OutputWindow: hwnd,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            ..Default::default()
        };
        let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
        let (mut swap_chain, mut device, mut context) = (None, None, None);
        // Safety: every pointer refers to a local that outlives the call.
        unsafe {
            D3D11CreateDeviceAndSwapChain(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&desc),
                Some(&mut swap_chain),
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let missing = || windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL);
        let mut d = Device {
            device: device.ok_or_else(missing)?,
            context: context.ok_or_else(missing)?,
            swap_chain: swap_chain.ok_or_else(missing)?,
            target: None,
        };
        d.create_target()?;
        Ok(d)
    }

    fn create_target(&mut self) -> Result<()> {
        // Safety: buffer 0 of our own swap chain.
        unsafe {
            let back: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
            self.device.CreateRenderTargetView(&back, None, Some(&mut self.target))
        }
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        self.target = None;
        // Safety: no view of the back buffers is left.
        unsafe {
            self.context.OMSetRenderTargets(None, None);
            self.swap_chain.ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        self.create_target()
    }
}

fn dropped_files(wparam: WPARAM) -> Vec<PathBuf> {
    let drop = HDROP(wparam.0 as *mut _);
    // Safety: the handle comes with WM_DROPFILES and is released with DragFinish.
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, None);
        let files = (0..count)
            .map(|i| {
                let mut buffer = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let length = DragQueryFileW(drop, i, Some(&mut buffer)) as usize;
                dialogs::path_from_wide(&buffer[..length])
            })
            .collect();
        DragFinish(drop);
        files
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(result) = input::handle(hwnd, message, wparam, lparam) {
        return result;
    }
    match message {
        WM_SIZE => {
            if wparam.0 as u32 != SIZE_MINIMIZED {
                let size = ((lparam.0 & 0xFFFF) as u32, ((lparam.0 >> 16) & 0xFFFF) as u32);
                PENDING.with_borrow_mut(|p| p.resize = Some(size));
            }
            return LRESULT(0);
        }
        WM_SYSCOMMAND if (wparam.0 & 0xFFF0) as u32 == SC_KEYMENU => return LRESULT(0),
        WM_DROPFILES => {
            let files = dropped_files(wparam);
            if !files.is_empty() {
                PENDING.with_borrow_mut(|p| p.drops.push(files));
            }
            return LRESULT(0);
        }
        // The app asks about unsaved changes itself; the main loop closes the window once it says quit.
        WM_CLOSE => {
            PENDING.with_borrow_mut(|p| p.close = true);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

pub fn run() -> Result<()> {
    // Safety: Win32 and Direct3D calls on this one thread, with handles that live until the end of the function.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("GTASAtool.ImGui");
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_CLASSDC,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(None, IDI_APPLICATION)?,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("GTASAtool"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1480,
            900,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let mut device = Device::new(hwnd)?;

        DragAcceptFiles(hwnd, true);
        let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
        let _ = UpdateWindow(hwnd);

        let windows_folder = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
        fonts::create_context(&windows_folder.join("Fonts").join("segoeui.ttf"));
        (*sys::igGetIO()).ConfigFlags |= sys::ImGuiConfigFlags_NavEnableKeyboard as i32;
        let mut imgui = ImguiRenderer::new(&device.device, &device.context)?;

        let platform = WinPlatform {
            hwnd,
            device: device.device.clone(),
            context: device.context.clone(),
            gpu: GpuModelRenderer::new(&device.device, &device.context).ok(),
        };
        let mut app = App::new(Box::new(platform));
        app.load_settings();

        // GTASAtoolGui FILE: open a file given on the command line.
        if let Some(file) = std::env::args_os().nth(1).map(PathBuf::from).filter(|f| f.exists()) {
            app.open(file);
        }

        let mut last_title = String::new();
        let mut last_frame = Instant::now();
        'main: loop {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
                if message.message == WM_QUIT {
                    break 'main;
                }
            }

            let pending = PENDING.with_borrow_mut(std::mem::take);
            if let Some((width, height)) = pending.resize {
                device.resize(width, height)?;
            }
            for files in pending.drops {
                app.drop_files(files);
            }
            if pending.close {
                app.request_close();
            }
            if IsIconic(hwnd).as_bool() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }

            let mut client = RECT::default();
            GetClientRect(hwnd, &mut client)?;
            let now = Instant::now();
            {
                let io = &mut *sys::igGetIO();
                io.DisplaySize = sys::ImVec2 { x: (client.right - client.left) as f32, y: (client.bottom - client.top) as f32 };
                io.DeltaTime = now.duration_since(last_frame).as_secs_f32().max(1.0e-5);
            }
            last_frame = now;

            sys::igNewFrame();
            app.frame();
            input::update_cursor(hwnd);
            sys::igRender();

            device.context.OMSetRenderTargets(Some(std::slice::from_ref(&device.target)), None);
            if let Some(target) = &device.target {
                device.context.ClearRenderTargetView(target, &clear_color());
            }
            imgui.draw(&*sys::igGetDrawData())?;
            let _ = device.swap_chain.Present(1, DXGI_PRESENT(0));

            let title = app.window_title();
            if title != last_title {
                SetWindowTextW(hwnd, PCWSTR(HSTRING::from(title.as_str()).as_ptr()))?;
                last_title = title;
            }
            if app.quit {
                DestroyWindow(hwnd)?;
                app.quit = false;
            }
        }

        app.shutdown();
        drop(app);
        drop(imgui);
        sys::igDestroyContext(std::ptr::null_mut());
        drop(device);
        let _ = UnregisterClassW(class_name, Some(instance.into()));
        if com.is_ok() {
            CoUninitialize();
        }
    }
    Ok(())
}
