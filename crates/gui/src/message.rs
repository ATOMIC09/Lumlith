//! The system's own message box with our icon, and the few other calls `--uninstall` needs.
//!
//! The task dialog is only in version 6 of the common controls. It is asked for here alone, through
//! an activation context from the manifest resource of the program, so the window's process stays
//! as it is.

use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
    ACTCTXW, ActivateActCtx, CreateActCtxW,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW};
use windows_sys::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_HICON_MAIN,
    TDF_VERIFICATION_FLAG_CHECKED,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetSystemMetricsForDpi,
    SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDCANCEL, IDCLOSE, IDRETRY, IMAGE_ICON, LoadImageW, MB_ICONERROR, MB_OK, MessageBoxW, SM_CXICON,
};

/// The id of the manifest resource that names the common controls 6 (see `build.rs`). Not 1, so
/// that the system does not apply it to the whole process.
const MANIFEST: u16 = 2;
/// The id of the icon resource.
const ICON: u16 = 1;
/// `ACTCTX_FLAG_RESOURCE_NAME_VALID`, which `windows-sys` does not have.
const RESOURCE_NAME_VALID: u32 = 0x008;
/// The id of "Remove", beside the system's ids of the other buttons.
const REMOVE: i32 = 100;

/// A button of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Go on with the removal.
    Remove,
    /// Look again.
    Retry,
    /// Leave things as they are; also Escape and the cross.
    Cancel,
    /// The only button of a plain sentence.
    Close,
}

impl Button {
    fn id(self) -> i32 {
        match self {
            Button::Remove => REMOVE,
            Button::Retry => IDRETRY,
            Button::Cancel => IDCANCEL,
            Button::Close => IDCLOSE,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Button::Remove => "Remove",
            Button::Retry => "Retry",
            Button::Cancel => "Cancel",
            Button::Close => "Close",
        }
    }
}

/// What a message box says.
#[derive(Default)]
pub struct Message<'a> {
    /// The large line.
    pub heading: Option<&'a str>,
    /// The text.
    pub content: &'a str,
    /// A tick with this text, set at first.
    pub tick: Option<&'a str>,
    /// The buttons; Enter presses the first.
    pub buttons: &'a [Button],
}

/// What the user did with a message.
pub struct Answer {
    /// The button pressed.
    pub button: Button,
    /// Whether the tick was set.
    pub ticked: bool,
}

/// Text as the system takes it.
fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// A resource's number where the system takes a name.
fn numbered(id: u16) -> *const u16 {
    std::ptr::without_provenance(usize::from(id))
}

/// Makes the boxes sharp on every display, as the window is.
pub fn sharp_at_every_scale() {
    // SAFETY: the call takes a constant; it only fails if the awareness is already set.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Makes the named mutex and keeps its handle until the process ends.
pub fn hold_mutex(name: &str) {
    let name = wide(name);
    // SAFETY: the name ends in zero and lives through the call; the handle is left to the system.
    unsafe {
        CreateMutexW(null(), 0, name.as_ptr());
    }
}

/// True while a process holds the named mutex.
pub fn mutex_exists(name: &str) -> bool {
    /// The least right there is on such an object.
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let name = wide(name);
    // SAFETY: the name ends in zero; a handle that was had is closed at once.
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if handle.is_null() {
            // One that may not be opened, as of an elevated window, is there all the same.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        windows_sys::Win32::Foundation::CloseHandle(handle);
        true
    }
}

/// `System32` as the system names it, never from `PATH` or a variable.
pub fn system_folder() -> Option<PathBuf> {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is writable and its length is given.
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    (length > 0 && length < buffer.len())
        .then(|| PathBuf::from(OsString::from_wide(&buffer[..length])))
}

type TaskDialog =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> i32;

/// The task dialog of version 6 of the common controls; `None` without the manifest resource.
fn task_dialog() -> Option<TaskDialog> {
    let program = wide(std::env::current_exe().ok()?);
    let library = wide("comctl32.dll");
    let context = ACTCTXW {
        cbSize: size_of::<ACTCTXW>() as u32,
        dwFlags: RESOURCE_NAME_VALID,
        lpSource: program.as_ptr(),
        lpResourceName: numbered(MANIFEST),
        ..Default::default()
    };
    // SAFETY: the texts live through the calls. The context stays active until the process ends,
    // as the boxes' controls are made under it. The function found has the type given.
    unsafe {
        let handle = CreateActCtxW(&context);
        let mut cookie = 0;
        if handle == INVALID_HANDLE_VALUE || ActivateActCtx(handle, &mut cookie) == 0 {
            return None;
        }
        let library = LoadLibraryW(library.as_ptr());
        if library.is_null() {
            return None;
        }
        let found = GetProcAddress(library, c"TaskDialogIndirect".as_ptr().cast())?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            TaskDialog,
        >(found))
    }
}

/// Shows the message and waits for the answer. A box that cannot be shown answers Cancel.
pub fn show(message: &Message) -> Answer {
    let mut answer = Answer {
        button: Button::Cancel,
        ticked: false,
    };
    let title = wide("Lumlith");
    let content = wide(message.content);
    let Some(dialog) = task_dialog() else {
        let _ = writeln!(std::io::stderr(), "error: no task dialog");
        // SAFETY: both texts end in zero and live through the call.
        unsafe {
            MessageBoxW(
                null_mut(),
                content.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        return answer;
    };
    let heading = message.heading.map(wide);
    let tick = message.tick.map(wide);
    let labels: Vec<Vec<u16>> = message.buttons.iter().map(|b| wide(b.label())).collect();
    let buttons: Vec<TASKDIALOG_BUTTON> = message
        .buttons
        .iter()
        .zip(&labels)
        .map(|(button, label)| TASKDIALOG_BUTTON {
            nButtonID: button.id(),
            pszButtonText: label.as_ptr(),
        })
        .collect();
    let pointer = |text: &Option<Vec<u16>>| text.as_ref().map_or(null(), |t| t.as_ptr());

    let mut config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: pointer(&heading),
        pszContent: content.as_ptr(),
        pszVerificationText: pointer(&tick),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: message.buttons.first().map_or(0, |b| b.id()),
        ..Default::default()
    };
    if tick.is_some() {
        config.dwFlags |= TDF_VERIFICATION_FLAG_CHECKED;
    }
    // SAFETY: the calls take numbers, and the resource is in the program's own module. The icon
    // stays until the process ends.
    let icon = unsafe {
        let side = GetSystemMetricsForDpi(SM_CXICON, GetDpiForSystem());
        LoadImageW(
            GetModuleHandleW(null()),
            numbered(ICON),
            IMAGE_ICON,
            side,
            side,
            0,
        )
    };
    if !icon.is_null() {
        config.dwFlags |= TDF_USE_HICON_MAIN;
        config.Anonymous1.hMainIcon = icon;
    }

    let (mut pressed, mut ticked) = (IDCANCEL, 0);
    // SAFETY: the config and all it points at live through the call, and the results are writable.
    let shown = unsafe { dialog(&config, &mut pressed, null_mut(), &mut ticked) };
    if shown >= 0 {
        answer.ticked = tick.is_some() && ticked != 0;
        if let Some(button) = message.buttons.iter().find(|b| b.id() == pressed) {
            answer.button = *button;
        }
    }
    answer
}
