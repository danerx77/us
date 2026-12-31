//! Implementacja Win32 (kompilowana tylko na Windows).
//!
//! Przegląd powierzchni FFI (każda funkcja ma poświadczenie w dokumentacji Microsoft):
//! * `kernel32`: `CreateFileW`, `DeviceIoControl`, `GetDriveTypeW`, `GetVolumeInformationW`,
//!   `GetDiskFreeSpaceExW`, `OpenProcess`, `GetProcessTimes`, `TerminateProcess`.
//! * `setupapi`: enumeracja interfejsów dysków (`GUID_DEVINTERFACE_DISK`) → mapowanie
//!   numeru dysku na identyfikator instancji PnP.
//! * `cfgmgr32`: `CM_Request_Device_EjectW` (odłączanie z wetami PnP), `CM_Locate_DevNodeW`,
//!   `CM_Enable_DevNode`, `CM_Get_Parent`, `CM_Reenumerate_DevNode`, `CM_Disable_DevNode`.
//! * `rstrtmgr`: Restart Manager — publiczna inspekcja blokad plików.
//! * `user32`: `WM_CLOSE` do głównego okna procesu blokującego (delikatne zamknięcie).
//! * `advapi32`: motyw Windows (`AppsUseLightTheme`).
//!
//! Kody IOCTL liczymy przez `ctl_code` z definicji `CTL_CODE` w `winioctl.h`
//! (`(DeviceType<<16)|(Access<<14)|(Function<<2)|Method`) zamiast wpisywać magiczne liczby.

#![allow(clippy::missing_safety_doc)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ejectra_core::device::{
    Device, DeviceId, DeviceKind, EjectOptions, EjectOutcome, LockOwner, LockSource, Volume,
};
use ejectra_core::error::{Error, Result};
use ejectra_core::provider::DeviceProvider;
use ejectra_core::service::{find_device, DeviceQuery};

// ---------------------------------------------------------------------------
// Typy bazowe i stałe
// ---------------------------------------------------------------------------

type Handle = *mut c_void;
const INVALID_HANDLE: Handle = -1_isize as Handle;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const FILE_READ_ATTRIBUTES: u32 = 0x0000_0080;
const OPEN_EXISTING: u32 = 3;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

/// `(t<<16)|(a<<14)|(f<<2)|m` — definicja `CTL_CODE` z winioctl.h.
const fn ctl_code(device_type: u32, function: u32, method: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2) | method
}

const IOCTL_STORAGE_BASE: u32 = 45; // FILE_DEVICE_MASS_STORAGE
const FILE_ANY_ACCESS: u32 = 0;
const FILE_READ_ACCESS: u32 = 1;
const METHOD_BUFFERED: u32 = 0;

/// Z winioctl.h: `CTL_CODE(IOCTL_STORAGE_BASE, 0x0420, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 =
    ctl_code(IOCTL_STORAGE_BASE, 0x0420, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// Z winioctl.h: `CTL_CODE(IOCTL_STORAGE_BASE, 0x0500, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
const IOCTL_STORAGE_QUERY_PROPERTY: u32 =
    ctl_code(IOCTL_STORAGE_BASE, 0x0500, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// Z winioctl.h: `CTL_CODE(IOCTL_STORAGE_BASE, 0x0202, METHOD_BUFFERED, FILE_READ_ACCESS)`.
const IOCTL_STORAGE_EJECT_MEDIA: u32 =
    ctl_code(IOCTL_STORAGE_BASE, 0x0202, METHOD_BUFFERED, FILE_READ_ACCESS);

const FILE_DEVICE_FILE_SYSTEM: u32 = 9;
/// `FSCTL_LOCK_VOLUME` = CTL_CODE(9, 6, BUFFERED, ANY).
const FSCTL_LOCK_VOLUME: u32 = ctl_code(FILE_DEVICE_FILE_SYSTEM, 6, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// `FSCTL_DISMOUNT_VOLUME` = CTL_CODE(9, 7, BUFFERED, ANY).
const FSCTL_DISMOUNT_VOLUME: u32 =
    ctl_code(FILE_DEVICE_FILE_SYSTEM, 7, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// `FSCTL_UNLOCK_VOLUME` = CTL_CODE(9, 8, BUFFERED, ANY).
const FSCTL_UNLOCK_VOLUME: u32 =
    ctl_code(FILE_DEVICE_FILE_SYSTEM, 8, METHOD_BUFFERED, FILE_ANY_ACCESS);
/// `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` = CTL_CODE(0x56, 0, BUFFERED, ANY) = 0x560000.
/// (Dziś nieużywany — grupowanie lecimy po numerze dysku; zachowany do fazy 2.)
#[allow(dead_code)]
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 =
    ctl_code(0x56, 0, METHOD_BUFFERED, FILE_ANY_ACCESS);

// cfgmgr32: tylko te kody, których znaczenia jesteśmy pewni z cfgmgr32.h.
const CR_SUCCESS: u32 = 0x0000_0000;
const CR_ACCESS_DENIED: u32 = 0x0000_0011;
const CR_REMOVE_VETOED: u32 = 0x0000_0017;

const ERROR_SUCCESS: u32 = 0;
const ERROR_MORE_DATA: u32 = 234;

/// GUID interfejsu dysku (setupapi.h): {53F56307-B6BF-11D0-94F2-00A0C91EFB8F}.
const GUID_DEVINTERFACE_DISK: Guid = Guid {
    data1: 0x53f5_6307,
    data2: 0xb6bf,
    data3: 0x11d0,
    data4: [0x94, 0xf2, 0x00, 0xa0, 0xc9, 0x1e, 0xfb, 0x8f],
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FileTime {
    low: u32,
    high: u32,
}

impl Default for FileTime {
    fn default() -> Self {
        FileTime { low: 0, high: 0 }
    }
}

impl FileTime {
    fn to_system_time(&self) -> Option<SystemTime> {
        filetime_to_system_time(self.high, self.low)
    }
}

/// FILETIME (100-ns jednostki od 1601-01-01) → SystemTime. Czysta funkcja (testowalna).
fn filetime_to_system_time(high: u32, low: u32) -> Option<SystemTime> {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000; // 1601 -> 1970
    let ticks = ((high as u64) << 32) | (low as u64);
    let unix_100ns = ticks.checked_sub(EPOCH_DIFF_100NS)?;
    let secs = unix_100ns / 10_000_000;
    let nanos = ((unix_100ns % 10_000_000) * 100) as u32;
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

// ---------------------------------------------------------------------------
// Deklaracje FFI
// ---------------------------------------------------------------------------

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: Handle,
    ) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn DeviceIoControl(
        device: Handle,
        code: u32,
        in_buffer: *const c_void,
        in_size: u32,
        out_buffer: *mut c_void,
        out_size: u32,
        bytes_returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn GetDriveTypeW(root_path_name: *const u16) -> u32;
    fn GetWindowsDirectoryW(buffer: *mut u16, size: u32) -> u32;
    fn GetVolumeInformationW(
        root_path_name: *const u16,
        volume_name_buffer: *mut u16,
        volume_name_size: u32,
        volume_serial_number: *mut u32,
        maximum_component_length: *mut u32,
        file_system_flags: *mut u32,
        file_system_name_buffer: *mut u16,
        file_system_name_size: u32,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        directory_name: *const u16,
        free_bytes_available: *mut u64,
        total_number_of_bytes: *mut u64,
        total_number_of_free_bytes: *mut u64,
    ) -> i32;
    fn GetLastError() -> u32;
    fn FormatMessageW(
        flags: u32,
        source: *const c_void,
        message_id: u32,
        language_id: u16,
        buffer: *mut u16,
        buffer_size: u32,
        arguments: *mut c_void,
    ) -> u32;
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> Handle;
    fn GetProcessTimes(
        process: Handle,
        creation_time: *mut FileTime,
        exit_time: *mut FileTime,
        kernel_time: *mut FileTime,
        user_time: *mut FileTime,
    ) -> i32;
    fn TerminateProcess(process: Handle, exit_code: u32) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // class_guid/dev_inst: pola układu struktury, odczytywane przez system
struct SpDevInfoData {
    cb_size: u32,
    class_guid: Guid,
    dev_inst: u32,
    reserved: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // flags/reserved: wymagane przez ABI SetupAPI
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: usize,
}

const DIGCF_PRESENT: u32 = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: u32 = 0x0000_0010;

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(
        class_guid: *const Guid,
        enumerator: *const u16,
        hwnd_parent: Handle,
        flags: u32,
    ) -> Handle;
    fn SetupDiDestroyDeviceInfoList(dev_info_set: Handle) -> i32;
    fn SetupDiEnumDeviceInfo(
        dev_info_set: Handle,
        member_index: u32,
        device_info_data: *mut SpDevInfoData,
    ) -> i32;
    fn SetupDiEnumDeviceInterfaces(
        dev_info_set: Handle,
        device_info_data: *mut SpDevInfoData,
        interface_class_guid: *const Guid,
        member_index: u32,
        device_interface_data: *mut SpDeviceInterfaceData,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        dev_info_set: Handle,
        device_interface_data: *mut SpDeviceInterfaceData,
        device_interface_detail_data: *mut c_void,
        device_interface_detail_data_size: u32,
        required_size: *mut u32,
        device_info_data: *mut SpDevInfoData,
    ) -> i32;
    fn SetupDiGetDeviceInstanceIdW(
        dev_info_set: Handle,
        device_info_data: *mut SpDevInfoData,
        device_instance_id: *mut u16,
        device_instance_id_size: u32,
        required_size: *mut u32,
    ) -> i32;
}

#[link(name = "cfgmgr32")]
extern "system" {
    fn CM_Request_Device_EjectW(
        dev_inst: u32,
        veto_type: *mut u32,
        veto_name: *mut u16,
        name_length: u32,
        flags: u32,
    ) -> u32;
    fn CM_Locate_DevNodeW(dev_inst: *mut u32, device_id: *const u16, flags: u32) -> u32;
    fn CM_Enable_DevNode(dev_inst: u32, flags: u32) -> u32;
    fn CM_Get_Parent(parent_dev_inst: *mut u32, dev_inst: u32, flags: u32) -> u32;
    fn CM_Reenumerate_DevNode(dev_inst: u32, flags: u32) -> u32;
    fn CM_Disable_DevNode(dev_inst: u32, flags: u32) -> u32;
}

/// Flaga `CM_Disable_DevNode`: `CM_DISABLE_ABSOLUTE` — nie pytaj sterownika, wyłącz od razu.
const CM_DISABLE_ABSOLUTE: u32 = 0x0000_0001;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RmUniqueProcess {
    pid: u32,
    process_start_time: FileTime,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // service_short_name/app_status/session_id/restartable: część układu RM_PROCESS_INFO
struct RmProcessInfo {
    process: RmUniqueProcess,
    app_name: [u16; 256],
    service_short_name: [u16; 64],
    application_type: i32,
    app_status: u32,
    session_id: u32,
    restartable: i32,
}

#[link(name = "rstrtmgr")]
extern "system" {
    fn RmStartSession(session_handle: *mut u32, session_flags: u32, session_key: *mut u16) -> u32;
    fn RmEndSession(session_handle: u32) -> u32;
    fn RmRegisterResources(
        session_handle: u32,
        num_files: u32,
        files: *const *const u16,
        num_applications: u32,
        applications: *mut c_void,
        num_services: u32,
        services: *const *const u16,
    ) -> u32;
    fn RmGetList(
        session_handle: u32,
        num_processes_needed: *mut u32,
        num_processes: *mut u32,
        process_info: *mut RmProcessInfo,
        reboot_reasons: *mut u32,
    ) -> u32;
}

type WndEnumProc = Option<extern "system" fn(hwnd: Handle, lparam: isize) -> i32>;

/// Stan wyszukiwania głównego okna procesu (przekazywany przez `EnumWindows`).
struct WindowSearch {
    pid: u32,
    hwnd: Handle,
}

extern "system" fn enum_windows_proc(hwnd: Handle, lparam: isize) -> i32 {
    let search = unsafe { &mut *(lparam as *mut WindowSearch) };
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == search.pid && unsafe { IsWindowVisible(hwnd) } != 0 {
        search.hwnd = hwnd;
        return 0; // stop enumeracji — znaleziono
    }
    1
}

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(enum_func: WndEnumProc, lparam: isize) -> i32;
    fn IsWindowVisible(hwnd: Handle) -> i32;
    fn GetWindowThreadProcessId(hwnd: Handle, process_id: *mut u32) -> u32;
    fn PostMessageW(hwnd: Handle, msg: u32, wparam: usize, lparam: isize) -> i32;
}

const WM_CLOSE: u32 = 0x0010;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        hkey: Handle,
        sub_key: *const u16,
        options: u32,
        sam_desired: u32,
        phk_result: *mut Handle,
    ) -> i32;
    fn RegQueryValueExW(
        hkey: Handle,
        value_name: *const u16,
        reserved: *mut u32,
        value_type: *mut u32,
        data: *mut u8,
        data_size: *mut u32,
    ) -> i32;
    fn RegCloseKey(hkey: Handle) -> i32;
}

const HKEY_CURRENT_USER: Handle = 0x8000_0001_isize as Handle;
const KEY_QUERY_VALUE: u32 = 0x0001;

// ---------------------------------------------------------------------------
// Pomocnicze
// ---------------------------------------------------------------------------

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_slice_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end])
}

/// Błąd bieżącego `GetLastError()` z komunikatem systemowym (FormatMessageW).
fn last_error(context: &str) -> Error {
    let code = unsafe { GetLastError() };
    let mut buf = [0u16; 512];
    // FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS
    let len = unsafe {
        FormatMessageW(
            0x0000_1000 | 0x0000_0200,
            std::ptr::null(),
            code,
            0x0409,
            buf.as_mut_ptr(),
            buf.len() as u32,
            std::ptr::null_mut(),
        )
    };
    let message = if len > 0 {
        let end = (len as usize).min(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_owned()
    } else {
        String::new()
    };
    if code == 5 {
        // ERROR_ACCESS_DENIED — GUI/CLI podpowiada uruchomienie jako administrator.
        return Error::AccessDenied { code };
    }
    Error::win32(code, format!("{context}: {message}"))
}

struct OwnedHandle(Handle);

impl OwnedHandle {
    fn get(&self) -> Handle {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn open_path(path: &str, access: u32) -> Option<OwnedHandle> {
    let w = wide(path);
    let handle = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE || handle.is_null() {
        None
    } else {
        Some(OwnedHandle(handle))
    }
}

/// Otwiera wolumen `\\.\X:` — najpierw pełnego dostępu, potem łagodniej
/// (część czytników kart bez nośnika odmawia GENERIC_READ|WRITE).
fn open_volume(letter: char) -> Option<OwnedHandle> {
    let path = format!(r"\\.\{letter}:");
    open_path(&path, GENERIC_READ | GENERIC_WRITE)
        .or_else(|| open_path(&path, GENERIC_READ))
        .or_else(|| open_path(&path, FILE_READ_ATTRIBUTES))
}

fn device_io_control(
    handle: Handle,
    code: u32,
    input: Option<&[u8]>,
    output: &mut [u8],
) -> Option<u32> {
    let mut bytes_returned: u32 = 0;
    let (in_ptr, in_size) = match input {
        Some(buf) => (buf.as_ptr() as *const c_void, buf.len() as u32),
        None => (std::ptr::null(), 0),
    };
    let ok = unsafe {
        DeviceIoControl(
            handle,
            code,
            in_ptr,
            in_size,
            output.as_mut_ptr() as *mut c_void,
            output.len() as u32,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 {
        Some(bytes_returned)
    } else {
        None
    }
}

/// `IOCTL_STORAGE_QUERY_PROPERTY` dla wybranego `StoragePropertyId`.
fn query_storage_property(handle: Handle, property_id: u32, output: &mut [u8]) -> bool {
    // STORAGE_PROPERTY_QUERY { PropertyId, QueryType = PropertyStandardQuery(0), AdditionalParameters[1] }
    let mut input = [0u8; 8];
    input[0..4].copy_from_slice(&property_id.to_le_bytes());
    device_io_control(handle, IOCTL_STORAGE_QUERY_PROPERTY, Some(&input), output).is_some()
}

/// Surowe wywołanie `IOCTL_STORAGE_QUERY_PROPERTY`: zwraca (bytes_returned, sukces).
/// Przy ERROR_INSUFFICIENT_BUFFER sterownik zwraca wymagany rozmiar w polu Size
/// deskryptora, więc wywołujący może ponowić z większym buforem zamiast porzucać wynik.
fn query_storage_property_raw(handle: Handle, property_id: u32, output: &mut [u8]) -> (u32, bool) {
    let mut input = [0u8; 8];
    input[0..4].copy_from_slice(&property_id.to_le_bytes());
    let mut bytes_returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            input.as_ptr() as *const c_void,
            input.len() as u32,
            output.as_mut_ptr() as *mut c_void,
            output.len() as u32,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    (bytes_returned, ok != 0)
}

/// Pobieranie STORAGE_DEVICE_DESCRIPTOR z ponowieniem przy zbyt małym buforze
/// (2-pass wg dokumentacji Microsoft). Zwraca pusty wynik, gdy sterownik odmawia.
fn query_storage_descriptor(handle: Handle) -> StorageDescriptorInfo {
    let mut buf = vec![0u8; 1024];
    let (returned, ok) = query_storage_property_raw(handle, 0 /* StorageDeviceProperty */, &mut buf);
    if ok {
        let n = (returned as usize).min(buf.len());
        return parse_storage_descriptor(&buf[..n.max(28).min(buf.len())]);
    }
    // Pole Size (offset 4) mówi, ile bajtów naprawdę trzeba — ponawiamy raz z nim.
    let needed = u32_at(&buf, 4) as usize;
    if needed > buf.len() && needed <= 65536 {
        buf.resize(needed, 0);
        let (returned2, ok2) =
            query_storage_property_raw(handle, 0 /* StorageDeviceProperty */, &mut buf);
        if ok2 {
            let n = (returned2 as usize).min(buf.len());
            return parse_storage_descriptor(&buf[..n.max(28).min(buf.len())]);
        }
    }
    // Nawet nieudane wywołanie mogło wypełnić początek bufora (nagłówek + część napisów).
    parse_storage_descriptor(&buf)
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    let mut buf = [0u8; 4];
    if offset + 4 <= bytes.len() {
        buf.copy_from_slice(&bytes[offset..offset + 4]);
    }
    u32::from_le_bytes(buf)
}

fn cstr_at(bytes: &[u8], offset: u32) -> Option<String> {
    let start = offset as usize;
    if start == 0 || start >= bytes.len() {
        return None;
    }
    let slice = &bytes[start..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let text = String::from_utf8_lossy(&slice[..end]).trim().to_owned();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Wynik parsowania `STORAGE_DEVICE_DESCRIPTOR`.
#[derive(Debug, Default)]
struct StorageDescriptorInfo {
    vendor: Option<String>,
    product: Option<String>,
    serial: Option<String>,
    /// `DeviceType` z deskryptora (7 = FILE_DEVICE_DISK).
    device_type: u8,
    /// Bajty `RemovableMedia` z deskryptora (sygnatura pomocnicza).
    removable_media: bool,
}

/// Parsuje `STORAGE_DEVICE_DESCRIPTOR`:
/// Version(0) Size(4) DeviceType(8) DeviceTypeModifier(9) RemovableMedia(10) CommandQueueing(11)
/// VendorIdOffset(12) ProductIdOffset(16) ProductRevisionOffset(20) SerialNumberOffset(24), potem napisy.
fn parse_storage_descriptor(bytes: &[u8]) -> StorageDescriptorInfo {
    if bytes.len() < 28 {
        return StorageDescriptorInfo::default();
    }
    StorageDescriptorInfo {
        vendor: cstr_at(bytes, u32_at(bytes, 12)),
        product: cstr_at(bytes, u32_at(bytes, 16)),
        serial: cstr_at(bytes, u32_at(bytes, 24)),
        device_type: bytes[8],
        removable_media: bytes[10] != 0,
    }
}

/// Wyciąga VEN_/PROD_ z identyfikatora instancji PnP, np.
/// `USBSTOR\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\...` -> ("SANDISK", "ULTRA").
/// Wiele tanich pendrive'ów raportuje puste napisy w STORAGE_DEVICE_DESCRIPTOR,
/// a instance ID i tak niesie producenta/model — to nasz fallback nazwy.
fn instance_id_vendor_product(instance_id: &str) -> (Option<String>, Option<String>) {
    let upper = instance_id.to_ascii_uppercase();
    let token = |key: &str| {
        upper
            .split('&')
            .find_map(|part| part.strip_prefix(key))
            .map(|v| v.replace('_', " ").trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    (token("VEN_"), token("PROD_"))
}

/// Heurystyka rozpoznania rodzaju urządzenia (czysta funkcja — testowalna).
fn classify_device(
    vendor: Option<&str>,
    product: Option<&str>,
    instance_id: Option<&str>,
    descriptor_type: u8,
) -> DeviceKind {
    let haystack = format!(
        "{} {}",
        vendor.unwrap_or_default(),
        product.unwrap_or_default()
    )
    .to_ascii_uppercase();
    // Czytnik kart: nazwa sugeruje kartę/czytnik albo jest to typowy „Generic Storage Device”
    // z magistrali USBSTOR (tak zgłasza się większość tanich czytników).
    let looks_like_generic_reader = haystack.contains("STORAGE DEVICE")
        && instance_id.is_some_and(|i| i.to_ascii_uppercase().contains("USBSTOR"));
    if haystack.contains("CARD")
        || haystack.contains("READER")
        || haystack.contains("CRW")
        || looks_like_generic_reader
    {
        return DeviceKind::UsbCardReader;
    }
    // Instancja USB/USBSTOR jest sama w sobie mocnym sygnałem dysku USB —
    // część pendrive'ów zwraca DeviceType != 7 albo puste stringsi deskryptora.
    if instance_id.is_some_and(|i| {
        let upper = i.to_ascii_uppercase();
        upper.contains("USBSTOR") || upper.contains("USB\\") || upper.starts_with("USB")
    }) {
        return DeviceKind::UsbDisk;
    }
    if descriptor_type == 7 {
        // FILE_DEVICE_DISK spoza USB (NVMe/SATA raportowane jako Unknown).
        return DeviceKind::Unknown;
    }
    DeviceKind::Unknown
}

/// Etykieta typu weta PnP (`PNP_VETO_TYPE` z cfgmgr32.h).
fn veto_type_label(code: u32) -> String {
    let names = [
        "Unknown",
        "LegacyDevice",
        "PendingClose",
        "WindowsApp",
        "WindowsService",
        "OutstandingOpen",
        "Device",
        "Driver",
        "IllegalDeviceRequest",
        "InsufficientPower",
        "NonDisableable",
        "LegacyDriver",
    ];
    names
        .get(code as usize)
        .map(|n| format!("PNP_Veto{n}"))
        .unwrap_or_else(|| format!("Unknown({code})"))
}

// ---------------------------------------------------------------------------
// SetupAPI: numer dysku -> identyfikator instancji PnP
// ---------------------------------------------------------------------------

/// Dla każdego interfejsu dysku (`GUID_DEVINTERFACE_DISK`) otwiera ścieżkę urządzenia,
/// pyta `IOCTL_STORAGE_GET_DEVICE_NUMBER` i wiąże numer dysku z instance ID z SetupAPI.
/// To pozwala grupować partycje i — co ważniejsze — znaleźć devnode do `CM_Request_Device_EjectW`.
fn disk_number_to_instance_and_path() -> HashMap<u32, (String, String)> {
    let mut map = HashMap::new();
    let set = unsafe {
        SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_DISK,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if set == INVALID_HANDLE || set.is_null() {
        return map;
    }

    let mut index: u32 = 0;
    loop {
        let mut dev_info: SpDevInfoData = unsafe { std::mem::zeroed() };
        dev_info.cb_size = std::mem::size_of::<SpDevInfoData>() as u32;
        let enum_ok =
            unsafe { SetupDiEnumDeviceInfo(set, index, &mut dev_info as *mut _) };
        index += 1;
        if enum_ok == 0 {
            break;
        }

        let mut iface: SpDeviceInterfaceData = unsafe { std::mem::zeroed() };
        iface.cb_size = std::mem::size_of::<SpDeviceInterfaceData>() as u32;
        let iface_ok = unsafe {
            SetupDiEnumDeviceInterfaces(
                set,
                &mut dev_info as *mut _,
                &GUID_DEVINTERFACE_DISK,
                0,
                &mut iface as *mut _,
            )
        };
        if iface_ok == 0 {
            continue;
        }

        // Dwa wywołania: rozmiar, potem dane. Ścieżka zaczyna się po polu cbSize (offset 4 bajty = 2 u16).
        let mut required: u32 = 0;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &mut iface as *mut _,
                std::ptr::null_mut(),
                0,
                &mut required,
                std::ptr::null_mut(),
            );
        }
        if required < 4 {
            continue;
        }
        let mut detail = vec![0u16; (required as usize) / 2 + 1];
        let detail_ok = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &mut iface as *mut _,
                detail.as_mut_ptr() as *mut c_void,
                required,
                &mut required,
                std::ptr::null_mut(),
            )
        };
        if detail_ok == 0 {
            continue;
        }
        // Pomijamy cbSize (pierwsze 2 u16).
        let device_path = wide_slice_to_string(&detail[2..]);

        // Bez praw administratora fizyczny dysk często otwiera się dopiero z FILE_READ_ATTRIBUTES;
        // zapytania storage działają przy takim uchwycie (wcześniej mapa bywała pusta).
        let Some(handle) = open_path(&device_path, GENERIC_READ | GENERIC_WRITE)
            .or_else(|| open_path(&device_path, GENERIC_READ))
            .or_else(|| open_path(&device_path, FILE_READ_ATTRIBUTES))
        else {
            continue;
        };
        let mut number_buf = [0u8; 12];
        let Some(_) = device_io_control(
            handle.get(),
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            None,
            &mut number_buf,
        ) else {
            continue;
        };
        let disk_number = u32_at(&number_buf, 4);

        let mut instance_buf = vec![0u16; 1024];
        let inst_ok = unsafe {
            SetupDiGetDeviceInstanceIdW(
                set,
                &mut dev_info as *mut _,
                instance_buf.as_mut_ptr(),
                instance_buf.len() as u32,
                std::ptr::null_mut(),
            )
        };
        if inst_ok != 0 {
            map.insert(disk_number, (wide_slice_to_string(&instance_buf), device_path.clone()));
        }
    }

    unsafe {
        SetupDiDestroyDeviceInfoList(set);
    }
    map
}

// ---------------------------------------------------------------------------
// cfgmgr32: lokalizacja devnode, odłączanie, przywracanie, power-off
// ---------------------------------------------------------------------------

fn last_os_code() -> u32 {
    unsafe { GetLastError() }
}

/// Znajduje devnode po identyfikatorze instancji. Próbujemy też wariantu „phantom”
/// (urządzenie odłączone, ale fizycznie nadal w porcie) — potrzebny przy przywracaniu.
fn locate_devnode(instance_id: &str) -> Result<u32> {
    let w = wide(instance_id);
    for flags in [0u32, 1, 4] {
        let mut dev_inst: u32 = 0;
        let cr = unsafe { CM_Locate_DevNodeW(&mut dev_inst, w.as_ptr(), flags) };
        if cr == CR_SUCCESS {
            return Ok(dev_inst);
        }
    }
    Err(Error::win32(
        last_os_code(),
        format!("CM_Locate_DevNodeW nie znalazł urządzenia {instance_id}"),
    ))
}

fn cr_to_error(cr: u32, context: &str) -> Error {
    if cr == CR_ACCESS_DENIED {
        Error::AccessDenied { code: cr }
    } else {
        Error::win32(cr, format!("{context} zwrócił CR=0x{cr:08X}"))
    }
}

// ---------------------------------------------------------------------------
// Provider
// ---------------------------------------------------------------------------

/// Provider Windows: enumeracja przez IOCTL + SetupAPI, odłączanie przez cfgmgr32.
pub struct WindowsProvider {
    show_all_storage: bool,
    stopped: Mutex<Vec<Device>>,
}

impl WindowsProvider {
    /// `show_all_storage` = pokaż także urządzenia nieremovable (opcja z konfiguracji).
    pub fn new(show_all_storage: bool) -> Self {
        WindowsProvider {
            show_all_storage,
            stopped: Mutex::new(Vec::new()),
        }
    }

    fn remember_stopped(&self, device: Device) {
        let mut stopped = self.stopped.lock().unwrap();
        if !stopped.iter().any(|d| d.id == device.id) {
            stopped.push(device);
        }
    }

    fn forget_stopped(&self, id: &DeviceId) {
        self.stopped
            .lock()
            .unwrap()
            .retain(|d| &d.id != id);
    }

    /// Świeże wykrywanie + walidacja: zawsze pracujemy na aktualnym stanie systemu.
    fn fresh_device(&self, id: &DeviceId) -> Result<Device> {
        let devices = self.discover()?;
        find_device(&devices, &DeviceQuery::InstanceId(id.0.clone())).cloned()
    }

    /// Wysunięcie nośnika: lock → dismount → `IOCTL_STORAGE_EJECT_MEDIA`.
    /// Ścieżka dla czytników kart i urządzeń bez devnode PnP.
    fn eject_media(&self, device: &Device) -> Result<()> {
        let letter = device
            .primary_volume()
            .and_then(|v| v.letter)
            .ok_or_else(|| {
                Error::Unsupported("brak litery dysku — nie można wysunąć nośnika".into())
            })?;
        let handle = open_volume(letter)
            .ok_or_else(|| last_error(&format!("otwarcie wolumenu {letter}:")))?;
        // Dismount jest best-effort: część sterowników odmawia, a eject i tak może się udać.
        let _ = device_io_control(handle.get(), FSCTL_LOCK_VOLUME, None, &mut []);
        let _ = device_io_control(handle.get(), FSCTL_DISMOUNT_VOLUME, None, &mut []);
        let mut sink = [0u8; 8];
        if device_io_control(handle.get(), IOCTL_STORAGE_EJECT_MEDIA, None, &mut sink).is_some() {
            Ok(())
        } else {
            let _ = device_io_control(handle.get(), FSCTL_UNLOCK_VOLUME, None, &mut []);
            Err(last_error("IOCTL_STORAGE_EJECT_MEDIA"))
        }
    }

    /// Klasowe odłączenie przez PnP — ścieżka używana przez natywne „Bezpieczne usuwanie sprzętu”.
    /// Sukces wyłącznie przy `CR_SUCCESS`. Weto wraca jako `Error::Vetoed` z nazwiskiem winowajcy.
    fn eject_via_pnp(&self, device: &Device) -> Result<()> {
        let instance = device.instance_id.as_deref().ok_or_else(|| {
            Error::Unsupported("urządzenie bez identyfikatora PnP".into())
        })?;
        let dev_inst = locate_devnode(instance)?;
        let mut veto_type: u32 = 0;
        let mut veto_name = [0u16; 260];
        let cr = unsafe {
            CM_Request_Device_EjectW(
                dev_inst,
                &mut veto_type,
                veto_name.as_mut_ptr(),
                veto_name.len() as u32,
                0,
            )
        };
        match cr {
            CR_SUCCESS => Ok(()),
            CR_REMOVE_VETOED => Err(Error::Vetoed {
                veto_type: veto_type_label(veto_type),
                veto_name: {
                    let name = wide_slice_to_string(&veto_name);
                    if name.is_empty() {
                        "nieznany (sterownik nie podał nazwy)".to_owned()
                    } else {
                        name
                    }
                },
            }),
            other => Err(cr_to_error(other, "CM_Request_Device_EjectW")),
        }
    }

    /// Power-off: wyłącz devnode (`CM_Disable_DevNode` + `CM_DISABLE_ABSOLUTE`).
    /// Urządzenie zostaje fizycznie w porcie, ale znika z systemu i gaśnie zasilanie
    /// (odpowiednik „Power off drives on stopping” z Safely Remove). Zwykle wymaga administratora.
    fn power_off_via_pnp(&self, device: &Device) -> Result<()> {
        let instance = device.instance_id.as_deref().ok_or_else(|| {
            Error::Unsupported("urządzenie bez identyfikatora PnP".into())
        })?;
        let dev_inst = locate_devnode(instance)?;
        let cr = unsafe { CM_Disable_DevNode(dev_inst, CM_DISABLE_ABSOLUTE) };
        if cr == CR_SUCCESS {
            Ok(())
        } else {
            Err(cr_to_error(cr, "CM_Disable_DevNode (wyłączenie urządzenia)"))
        }
    }
}

impl DeviceProvider for WindowsProvider {
    fn set_show_all_storage_devices(&mut self, show_all: bool) {
        self.show_all_storage = show_all;
    }

    fn discover(&self) -> Result<Vec<Device>> {
        // Mapowanie numer dysku -> instance ID liczymy raz na przebieg (SetupAPI jest drogi).
        let instance_by_disk = disk_number_to_instance_and_path();

        // Rekordy surowe, grupowane potem po numerze dysku fizycznego.
        struct RawVolume {
            volume: Volume,
            disk_number: Option<u32>,
            vendor: Option<String>,
            product: Option<String>,
            serial: Option<String>,
            instance_id: Option<String>,
            kind: DeviceKind,
            removable: bool,
        }

        let mut raw: Vec<RawVolume> = Vec::new();

        for letter in 'A'..='Z' {
            let root = format!(r"{letter}:\");
            let root_w = wide(&root);
            let drive_type = unsafe { GetDriveTypeW(root_w.as_ptr()) };
            // Tylko dyski lokalne/wymienne. Sieciowe (4) i optyczne (5) poza zakresem v1.
            if drive_type != DRIVE_REMOVABLE && drive_type != DRIVE_FIXED {
                continue;
            }

            let Some(handle) = open_volume(letter) else {
                // Np. pusty czytnik kart: Windows nie otwiera wolumenu bez nośnika.
                // (Enumeracja samych czytników bez karty to faza 2 — patrz plan-dzialania.md.)
                continue;
            };

            // Wymienialność wg sterownika magazynu (USB-bridge zgłasza ją także dla dysków „Fixed”).
            let mut rem_buf = [0u8; 8];
            let removable_prop =
                query_storage_property(handle.get(), 1 /* StorageDeviceRemovableProperty */, &mut rem_buf)
                    .then_some(rem_buf[0] != 0);
            let removable = removable_prop.unwrap_or(drive_type == DRIVE_REMOVABLE);

            let mut descriptor = query_storage_descriptor(handle.get());
            // Bajty RemovableMedia z deskryptora to drugi, niezależny sygnał wymienialności.
            let removable = removable || descriptor.removable_media;

            // Numer dysku i instance ID liczymy PRZED filtrem: dysk na magistrali USB
            // pokazujemy zawsze (nawet gdy obudowa zgłasza go jako "stały"/nieremovable —
            // typowe dla dysków USB 2.0/3.0 w kieszeniach), bez wymuszania opcji
            // "Wszystkie dyski" (ta dokłada dopiero dyski wewnętrzne SATA/NVMe).
            let mut number_buf = [0u8; 12];
            let disk_number = device_io_control(
                handle.get(),
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                None,
                &mut number_buf,
            )
            .map(|_| u32_at(&number_buf, 4));
            let instance_id = disk_number
                .and_then(|n| instance_by_disk.get(&n).map(|(inst, _)| inst.clone()));
            let is_usb_bus = instance_id.as_deref().is_some_and(|i| {
                i.to_ascii_uppercase().contains("USB")
            });
            if !removable && !is_usb_bus && !self.show_all_storage {
                continue;
            }

            // Etykieta / system plików.
            let mut label_buf = [0u16; 261];
            let mut fs_buf = [0u16; 16];
            let mut serial_no: u32 = 0;
            let mut max_comp: u32 = 0;
            let mut fs_flags: u32 = 0;
            let vol_ok = unsafe {
                GetVolumeInformationW(
                    root_w.as_ptr(),
                    label_buf.as_mut_ptr(),
                    label_buf.len() as u32,
                    &mut serial_no,
                    &mut max_comp,
                    &mut fs_flags,
                    fs_buf.as_mut_ptr(),
                    fs_buf.len() as u32,
                )
            };
            if vol_ok == 0 {
                continue;
            }

            let mut free_avail: u64 = 0;
            let mut total: u64 = 0;
            let mut free_total: u64 = 0;
            unsafe {
                GetDiskFreeSpaceExW(
                    root_w.as_ptr(),
                    &mut free_avail,
                    &mut total,
                    &mut free_total,
                );
            }

            // Fallback producent/model z instance ID, gdy deskryptor ich nie podaje
            // (częste u tanich pendrive'ów USB — inaczej UI pokazuje generyczną nazwę).
            if descriptor.vendor.is_none() || descriptor.product.is_none() {
                let (inst_vendor, inst_product) = instance_id
                    .as_deref()
                    .map(instance_id_vendor_product)
                    .unwrap_or_default();
                if descriptor.vendor.is_none() {
                    descriptor.vendor = inst_vendor;
                }
                if descriptor.product.is_none() {
                    descriptor.product = inst_product;
                }
            }

            // Gdy deskryptor z wolumenu jest pusty, pytamy jeszcze przez ścieżkę interfejsu
            // dysku (GUID_DEVINTERFACE_DISK) — to kanoniczna droga dla metadanych dysku.
            if descriptor.vendor.is_none()
                && descriptor.product.is_none()
                && descriptor.serial.is_none()
            {
                if let Some((_, path)) =
                    disk_number.and_then(|n| instance_by_disk.get(&n))
                {
                    if let Some(dhandle) = open_path(path, GENERIC_READ)
                        .or_else(|| open_path(path, FILE_READ_ATTRIBUTES))
                    {
                        let by_disk = query_storage_descriptor(dhandle.get());
                        if descriptor.vendor.is_none() {
                            descriptor.vendor = by_disk.vendor;
                        }
                        if descriptor.product.is_none() {
                            descriptor.product = by_disk.product;
                        }
                        if descriptor.serial.is_none() {
                            descriptor.serial = by_disk.serial;
                        }
                        if descriptor.device_type == 0 {
                            descriptor.device_type = by_disk.device_type;
                        }
                        if by_disk.removable_media {
                            descriptor.removable_media = true;
                        }
                    }
                }
            }

            let kind = classify_device(
                descriptor.vendor.as_deref(),
                descriptor.product.as_deref(),
                instance_id.as_deref(),
                descriptor.device_type,
            );

            raw.push(RawVolume {
                volume: Volume {
                    letter: Some(letter),
                    mount_point: None,
                    label: wide_slice_to_string(&label_buf),
                    filesystem: wide_slice_to_string(&fs_buf),
                    total_bytes: total,
                    free_bytes: free_total,
                },
                disk_number,
                vendor: descriptor.vendor,
                product: descriptor.product,
                serial: descriptor.serial,
                instance_id,
                kind,
                removable,
            });
        }

        // Dysk systemowy (z katalogiem Windows) nigdy nie trafia na listę odłączania —
        // nawet z włączoną opcją "Wszystkie dyski" (nie da się bezpiecznie odłączyć
        // dysku, na którym działa system).
        let system_disk = system_drive_letter().and_then(|sys_letter| {
            raw.iter()
                .find(|r| r.volume.letter.map(|c| c.to_ascii_uppercase()) == Some(sys_letter))
                .and_then(|r| r.disk_number)
        });

        // Grupowanie partycji jednego dysku fizycznego w jedną pozycję menu.
        let mut devices: Vec<Device> = Vec::new();
        // Klucz grupowania: numer dysku fizycznego; bez numeru — osobna grupa per litera.
        let mut index_by_key: HashMap<String, usize> = HashMap::new();

        for rec in raw {
            if system_disk.is_some() && rec.disk_number == system_disk {
                continue;
            }
            let key = match rec.disk_number {
                Some(n) => format!("disk{n}"),
                None => format!("letter{:?}", rec.volume.letter),
            };
            let idx = match index_by_key.get(&key) {
                Some(&i) => i,
                None => {
                    let idx = devices.len();
                    index_by_key.insert(key, idx);
                    // Stabilny identyfikator: instance ID > serial+model > numer dysku w sesji.
                    let id = if let Some(inst) = &rec.instance_id {
                        inst.clone()
                    } else if let Some(serial) = &rec.serial {
                        format!(
                            "{}-{}-{}",
                            rec.vendor.as_deref().unwrap_or("USB"),
                            rec.product.as_deref().unwrap_or("DISK"),
                            serial
                        )
                        .trim_matches('-')
                        .to_owned()
                    } else {
                        format!("disk-{:?}", rec.disk_number)
                    };
                    let letters = rec.volume.letter.map(|c| c.to_string()).unwrap_or_default();
                    let display_name = device_display_name(
                        rec.vendor.as_deref(),
                        rec.product.as_deref(),
                        Some(rec.volume.label.as_str()),
                        &letters,
                    );
                    devices.push(Device {
                        id: DeviceId(id),
                        display_name,
                        vendor: rec.vendor.clone(),
                        product: rec.product.clone(),
                        serial: rec.serial.clone(),
                        kind: rec.kind,
                        instance_id: rec.instance_id.clone(),
                        disk_number: rec.disk_number,
                        volumes: Vec::new(),
                        removable: rec.removable,
                        media_present: true,
                    });
                    idx
                }
            };
            devices[idx].volumes.push(rec.volume);
        }

        // Dyski fizyczne bez żadnego wolumenu z literą (nieformatowany dysk USB,
        // partycja bez litery, pusty czytnik kart) dokładamy z samej enumeracji
        // interfejsów dysku — inaczej byłyby niewidoczne mimo podłączenia.
        let covered: Vec<u32> = devices.iter().filter_map(|d| d.disk_number).collect();
        for (num, (inst, path)) in &instance_by_disk {
            if covered.contains(num) || Some(*num) == system_disk {
                continue;
            }
            if devices
                .iter()
                .any(|d| d.instance_id.as_deref() == Some(inst.as_str()))
            {
                continue;
            }
            let Some(handle) = open_path(path, GENERIC_READ)
                .or_else(|| open_path(path, FILE_READ_ATTRIBUTES))
            else {
                continue;
            };
            let mut desc = query_storage_descriptor(handle.get());
            if desc.vendor.is_none() || desc.product.is_none() {
                let (inst_vendor, inst_product) = instance_id_vendor_product(inst);
                if desc.vendor.is_none() {
                    desc.vendor = inst_vendor;
                }
                if desc.product.is_none() {
                    desc.product = inst_product;
                }
            }
            let mut rem_buf = [0u8; 8];
            let removable = desc.removable_media
                || query_storage_property(handle.get(), 1, &mut rem_buf)
                    .then_some(rem_buf[0] != 0)
                    .unwrap_or(false);
            let is_usb_bus = inst.to_ascii_uppercase().contains("USB");
            if !removable && !is_usb_bus && !self.show_all_storage {
                continue;
            }
            let kind = classify_device(
                desc.vendor.as_deref(),
                desc.product.as_deref(),
                Some(inst.as_str()),
                desc.device_type,
            );
            let fallback_label = format!("Dysk fizyczny {num}");
            let display_name = device_display_name(
                desc.vendor.as_deref(),
                desc.product.as_deref(),
                Some(fallback_label.as_str()),
                "",
            );
            devices.push(Device {
                id: DeviceId(inst.clone()),
                display_name,
                vendor: desc.vendor,
                product: desc.product,
                serial: desc.serial,
                kind,
                instance_id: Some(inst.clone()),
                disk_number: Some(*num),
                volumes: Vec::new(),
                removable,
                media_present: kind != DeviceKind::UsbCardReader,
            });
        }

        // Stabilna kolejność w menu zasobnika: najpierw pozycje z literą (po literze),
        // potem dyski bez wolumenu (po numerze dysku fizycznego).
        devices.sort_by_key(|d| {
            let letters = d.letters_label();
            if letters.is_empty() {
                format!("~{}", d.disk_number.unwrap_or(u32::MAX))
            } else {
                letters
            }
        });
        Ok(devices)
    }

    fn eject(&self, id: &DeviceId, opts: &EjectOptions) -> Result<EjectOutcome> {
        // Świeże dane + rewalidacja tożsamości tuż przed operacją (urządzenie mogło zniknąć).
        let device = self.fresh_device(id)?;

        if opts.power_off {
            self.power_off_via_pnp(&device)?;
            self.remember_stopped(device);
            return Ok(EjectOutcome { device_id: id.clone() });
        }

        let eject_media_only = opts.eject_media_only
            || (device.kind == DeviceKind::UsbCardReader && !opts.eject_entire_device);

        if eject_media_only {
            self.eject_media(&device)?;
        } else if device.instance_id.is_some() {
            self.eject_via_pnp(&device)?;
        } else {
            // Brak devnode (rzadkie przypadki sterowników magazynu): ostatnia deska to wysunięcie nośnika.
            self.eject_media(&device)?;
        }
        self.remember_stopped(device);
        Ok(EjectOutcome { device_id: id.clone() })
    }

    fn return_device(&self, id: &DeviceId) -> Result<()> {
        // Urządzenie przywracamy z migawki zatrzymanych (nadal tkwi w porcie jako „phantom”).
        let snapshot = self
            .stopped
            .lock()
            .unwrap()
            .iter()
            .find(|d| &d.id == id)
            .cloned();
        let instance_id = match &snapshot {
            Some(d) => d
                .instance_id
                .clone()
                .or_else(|| id.0.contains('\\').then(|| id.0.clone())),
            None => id.0.contains('\\').then(|| id.0.clone()),
        }
        .ok_or_else(|| Error::NotFound(id.to_string()))?;

        let dev_inst = locate_devnode(&instance_id)?;
        let cr = unsafe { CM_Enable_DevNode(dev_inst, 0) };
        if cr == CR_SUCCESS {
            self.forget_stopped(id);
            return Ok(());
        }
        // Plan B: ponowna enumeracja rodzica (urządzenie zgłasza się od nowa do PnP).
        let mut parent: u32 = 0;
        if unsafe { CM_Get_Parent(&mut parent, dev_inst, 0) } == CR_SUCCESS
            && unsafe { CM_Reenumerate_DevNode(parent, 0) } == CR_SUCCESS
        {
            self.forget_stopped(id);
            return Ok(());
        }
        Err(cr_to_error(cr, "CM_Enable_DevNode (przywracanie urządzenia)"))
    }

    fn locks(&self, id: &DeviceId) -> Result<Vec<LockOwner>> {
        let device = self.fresh_device(id)?;
        let mut wide_paths: Vec<Vec<u16>> = Vec::new();
        for volume in &device.volumes {
            if let Some(root) = volume.root_path() {
                let text = root.to_string_lossy();
                let text = if text.ends_with('\\') || text.ends_with('/') {
                    text.into_owned()
                } else {
                    format!("{text}\\")
                };
                wide_paths.push(wide(&text));
            }
        }
        if wide_paths.is_empty() {
            return Ok(Vec::new());
        }

        // Guard sesji Restart Managera — zawsze kończymy sesję (Drop).
        struct SessionGuard(u32);
        impl Drop for SessionGuard {
            fn drop(&mut self) {
                unsafe {
                    RmEndSession(self.0);
                }
            }
        }

        let mut session: u32 = 0;
        let mut key = [0u16; 33];
        let rc = unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) };
        if rc != ERROR_SUCCESS {
            return Err(Error::win32(rc, format!("RmStartSession zwrócił {rc}")));
        }
        let _guard = SessionGuard(session);

        let file_ptrs: Vec<*const u16> = wide_paths.iter().map(|p| p.as_ptr()).collect();
        let rc = unsafe {
            RmRegisterResources(
                session,
                file_ptrs.len() as u32,
                file_ptrs.as_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(Error::win32(rc, format!("RmRegisterResources zwrócił {rc}")));
        }

        let mut needed: u32 = 0;
        let mut total: u32 = 0;
        let mut reasons: u32 = 0;
        let rc = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut total,
                std::ptr::null_mut(),
                &mut reasons,
            )
        };
        if rc == ERROR_SUCCESS {
            return Ok(Vec::new()); // zero blokujących procesów
        }
        if rc != ERROR_MORE_DATA {
            return Err(Error::win32(rc, format!("RmGetList zwrócił {rc}")));
        }

        let zeroed: RmProcessInfo = unsafe { std::mem::zeroed() };
        let mut infos = vec![zeroed; needed as usize];
        total = 0;
        let rc = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut total,
                infos.as_mut_ptr(),
                &mut reasons,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(Error::win32(rc, format!("RmGetList zwrócił {rc}")));
        }
        infos.truncate(total as usize);

        let own_pid = std::process::id();
        let owners = infos
            .iter()
            .filter(|info| info.process.pid != own_pid)
            .map(|info| {
                // RM_APPLICATION_TYPE: 0 Unknown, 1 MainWindow, 2 OtherWindow, 3 Service,
                // 4 Explorer, 5 Console, 6 Critical. Delikatny WM_CLOSE ma sens tylko dla okienkowych.
                let graceful = matches!(info.application_type, 1 | 2 | 4);
                LockOwner {
                    pid: info.process.pid,
                    process_name: wide_slice_to_string(&info.app_name),
                    // Restart Manager nie zwraca ścieżki pliku; dokładną ścieżkę pokaże dopiero
                    // opcjonalna faza natywnych uchwytów (patrz plan-dzialania.md).
                    path: None,
                    source: LockSource::RestartManager,
                    can_close_gracefully: graceful,
                    process_started_at: info.process.process_start_time.to_system_time(),
                }
            })
            .collect();
        Ok(owners)
    }

    fn close_locking_app(&self, owner: &LockOwner) -> Result<()> {
        // Szukamy głównego okna procesu i wysyłamy WM_CLOSE (aplikacja może pokazać
        // dialog „Zapisać zmiany?” — to celowe: nigdy nie niszczymy niezapisanej pracy po cichu).
        let mut search = WindowSearch {
            pid: owner.pid,
            hwnd: std::ptr::null_mut(),
        };
        let _ = unsafe {
            EnumWindows(
                Some(enum_windows_proc),
                &mut search as *mut WindowSearch as isize,
            )
        };
        // EnumWindows zwraca 0 także po naszym „stop” w callbacku, więc o powodzeniu
        // decyduje znalezienie okna, a nie wartość zwracana.
        if search.hwnd.is_null() {
            return Err(Error::Unsupported(format!(
                "nie znaleziono głównego okna procesu {} (PID {}); aplikacja może nie mieć okna",
                owner.process_name, owner.pid
            )));
        }
        let posted = unsafe { PostMessageW(search.hwnd, WM_CLOSE, 0, 0) };
        if posted == 0 {
            return Err(last_error("PostMessageW(WM_CLOSE)"));
        }
        Ok(())
    }

    fn terminate_owner(&self, owner: &LockOwner, confirmed: bool) -> Result<()> {
        // Brama bezpieczeństwa niezależna od GUI (trait też ją ma — obrona w głąb):
        if !confirmed {
            return Err(Error::NotPermitted(
                "zakończenie procesu wymaga potwierdzenia użytkownika".into(),
            ));
        }
        // Chronimy przed ponownym użyciem PID: bez czasu startu nie zabijamy.
        let expected_start = owner.process_started_at.ok_or_else(|| {
            Error::NotPermitted(
                "brak czasu startu procesu właściciela — nie można wykluczyć ponownego użycia PID"
                    .into(),
            )
        })?;

        // PROCESS_TERMINATE | PROCESS_QUERY_INFORMATION
        let handle = OwnedHandle(unsafe { OpenProcess(0x0001 | 0x0400, 0, owner.pid) });
        if handle.get().is_null() || handle.get() == INVALID_HANDLE {
            return Err(last_error(&format!("OpenProcess(PID {})", owner.pid)));
        }
        let mut created = FileTime::default();
        let mut exited = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let ok = unsafe {
            GetProcessTimes(
                handle.get(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        let _ = (exited, kernel, user);
        if ok == 0 {
            return Err(last_error("GetProcessTimes"));
        }
        if created.to_system_time() != Some(expected_start) {
            return Err(Error::NotPermitted(format!(
                "PID {} nie należy już do {} (inny czas startu) — przerwano",
                owner.pid, owner.process_name
            )));
        }
        let killed = unsafe { TerminateProcess(handle.get(), 1) };
        if killed == 0 {
            return Err(last_error("TerminateProcess"));
        }
        Ok(())
    }

    fn stopped_devices(&self) -> Vec<Device> {
        self.stopped.lock().unwrap().clone()
    }
}

/// Litera dysku z katalogiem Windows (zwykle C:) — do wykluczenia dysku systemowego z listy.
fn system_drive_letter() -> Option<char> {
    let mut buf = [0u16; 260];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len == 0 {
        return None;
    }
    let path = wide_slice_to_string(&buf[..(len as usize).min(buf.len())]);
    path.chars()
        .next()
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
}

/// Nazwa początkowa urządzenia: model producenta z literą dysku, np. „SanDisk Ultra (E:)”.
/// Gdy deskryptor i instance ID nie dają producenta/modelu, używamy etykiety wolumenu
/// (tak robi Safely Remove — użytkownik widzi swoją nazwę pendrive'a, nie generyk).
fn device_display_name(
    vendor: Option<&str>,
    product: Option<&str>,
    volume_label: Option<&str>,
    letter: &str,
) -> String {
    let mut technical = match (vendor, product) {
        (Some(v), Some(p)) if !p.trim().is_empty() => format!("{v} {p}").trim().to_owned(),
        (_, Some(p)) if !p.trim().is_empty() => p.to_owned(),
        (Some(v), _) if !v.trim().is_empty() => v.to_owned(),
        _ => String::new(),
    };
    if technical.trim().is_empty() {
        technical = volume_label
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .unwrap_or("")
            .to_owned();
    }
    if technical.is_empty() {
        if letter.is_empty() {
            "USB Mass Storage Device".to_owned()
        } else {
            format!("USB Mass Storage Device ({letter}:)")
        }
    } else if letter.is_empty() {
        technical
    } else {
        format!("{technical} ({letter}:)")
    }
}

/// Czy system jest w trybie ciemnym (rejestr Personalize → AppsUseLightTheme).
/// Brak odczytu = jasny (zgodnie z konwencją „jeżeli preferencja niedostępna, jasny”).
pub fn system_prefers_dark() -> bool {
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let mut hkey: Handle = std::ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if rc != 0 || hkey.is_null() {
        return false;
    }
    let value_name = wide("AppsUseLightTheme");
    let mut value_type: u32 = 0;
    let mut value: u32 = 0;
    let mut value_size: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            std::ptr::null_mut(),
            &mut value_type,
            &mut value as *mut u32 as *mut u8,
            &mut value_size,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    rc == 0 && value == 0
}

// ---------------------------------------------------------------------------
// Testy czystych funkcji (parsowanie deskryptora, klasyfikacja, FILETIME)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctl_codes_match_winioctl_h() {
        // Wartości policzone ręcznie z definicji winioctl.h.
        assert_eq!(IOCTL_STORAGE_GET_DEVICE_NUMBER, 0x002D_1080);
        assert_eq!(IOCTL_STORAGE_QUERY_PROPERTY, 0x002D_1400);
        assert_eq!(IOCTL_STORAGE_EJECT_MEDIA, 0x002D_4808);
        assert_eq!(FSCTL_LOCK_VOLUME, 0x0009_0018);
        assert_eq!(FSCTL_DISMOUNT_VOLUME, 0x0009_001C);
        assert_eq!(IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, 0x0056_0000);
    }

    #[test]
    fn parses_storage_descriptor() {
        let mut buf = vec![0u8; 128];
        buf[8] = 7; // FILE_DEVICE_DISK
        buf[10] = 1; // RemovableMedia
        let put = |buf: &mut [u8], at: usize, s: &[u8]| {
            buf[at..at + s.len()].copy_from_slice(s);
        };
        let off = |buf: &mut [u8], at: usize, v: u32| {
            buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
        };
        put(&mut buf, 28, b"SanDisk\0");
        put(&mut buf, 40, b"Ultra\0");
        put(&mut buf, 52, b"4C530001\0");
        off(&mut buf, 12, 28);
        off(&mut buf, 16, 40);
        off(&mut buf, 24, 52);

        let info = parse_storage_descriptor(&buf);
        assert_eq!(info.vendor.as_deref(), Some("SanDisk"));
        assert_eq!(info.product.as_deref(), Some("Ultra"));
        assert_eq!(info.serial.as_deref(), Some("4C530001"));
        assert_eq!(info.device_type, 7);
        assert!(info.removable_media);
    }

    #[test]
    fn classifies_card_reader_and_usb_disk() {
        assert_eq!(
            classify_device(Some("Generic"), Some("Storage Device"), Some("USBSTOR\\X"), 7),
            DeviceKind::UsbCardReader
        );
        assert_eq!(
            classify_device(Some("SanDisk"), Some("Ultra"), Some("USBSTOR\\DISK&VEN_SANDISK"), 7),
            DeviceKind::UsbDisk
        );
        assert_eq!(
            classify_device(Some("WDC"), Some("WD Elements"), Some("USBSTOR\\DISK"), 7),
            DeviceKind::UsbDisk
        );
        assert_eq!(classify_device(None, None, Some("SCSI\\DISK"), 7), DeviceKind::Unknown);
        // Pusty deskryptor (DeviceType 0), ale instancja USBSTOR — to wciąż dysk USB.
        assert_eq!(
            classify_device(None, None, Some("USBSTOR\\DISK&VEN_GENERIC&PROD_FLASH"), 0),
            DeviceKind::UsbDisk
        );
    }

    #[test]
    fn parses_instance_id_tokens_and_label_fallback() {
        let (vendor, product) = instance_id_vendor_product(
            "USBSTOR\\DISK&VEN_SANDISK&PROD_ULTRA&REV_1.00\\4C530001&0",
        );
        assert_eq!(vendor.as_deref(), Some("SANDISK"));
        assert_eq!(product.as_deref(), Some("ULTRA"));

        // Brak producenta/modelu -> nazwa z etykiety wolumenu (priorytet przed generykiem).
        assert_eq!(
            device_display_name(None, None, Some("PENDRIVE"), "E"),
            "PENDRIVE (E:)"
        );
        // Producent/model wygrywają z etykietą.
        assert_eq!(
            device_display_name(Some("SanDisk"), Some("Ultra"), Some("PENDRIVE"), "E"),
            "SanDisk Ultra (E:)"
        );
        // Wszystko puste -> generyk jak dawniej.
        assert_eq!(
            device_display_name(None, None, Some(""), "E"),
            "USB Mass Storage Device (E:)"
        );
    }

    #[test]
    fn filetime_epoch_conversion() {
        // 116444736000000000 ticków 100ns = 0x019D_B1DE_D53E_8000 = 1970-01-01T00:00:00Z.
        let t = filetime_to_system_time(0x019D_B1DE, 0xD53E_8000).unwrap();
        assert_eq!(t, UNIX_EPOCH);
        assert_eq!(filetime_to_system_time(0, 0), None);
    }

    #[test]
    fn veto_labels() {
        assert_eq!(veto_type_label(3), "PNP_VetoWindowsApp");
        assert_eq!(veto_type_label(99), "Unknown(99)");
    }
}
