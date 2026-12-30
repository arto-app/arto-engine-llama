//! The Vulkan loader, found at run time instead of at link time.
//!
//! ggml's Vulkan backend calls a few loader entry points by name and resolves
//! the rest through `vkGetInstanceProcAddr`, so a build that links the loader
//! cannot start on a machine without one. These definitions take the loader's
//! place at link time and forward to `libvulkan.so.1` or `vulkan-1.dll` when
//! it is there. When it is not, `vkGetInstanceProcAddr` answers null, the
//! backend's instance init fails, ggml registers no Vulkan device, and the
//! CPU answers instead. The linker says when ggml starts calling an entry
//! point not listed here.

use libloading::Library;
use std::ffi::{c_char, c_void};
use std::sync::OnceLock;

type VoidFunction = unsafe extern "system" fn();

fn loader() -> Option<&'static Library> {
    static LOADER: OnceLock<Option<Library>> = OnceLock::new();
    LOADER
        .get_or_init(|| {
            let library = open();
            tracing::debug!(found = library.is_some(), "looked for the Vulkan loader");
            library
        })
        .as_ref()
}

#[cfg(windows)]
fn open() -> Option<Library> {
    use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library as Windows};
    // System32 only: the loader must not be taken from the working directory.
    unsafe { Windows::load_with_flags("vulkan-1.dll", LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .ok()
        .map(Library::from)
}

#[cfg(not(windows))]
fn open() -> Option<Library> {
    unsafe { Library::new("libvulkan.so.1") }.ok()
}

fn entry<T: Copy>(name: &[u8]) -> Option<T> {
    let symbol = unsafe { loader()?.get::<T>(name) }.ok()?;
    Some(*symbol)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetInstanceProcAddr(
    instance: *mut c_void,
    name: *const c_char,
) -> Option<VoidFunction> {
    type Entry = unsafe extern "system" fn(*mut c_void, *const c_char) -> Option<VoidFunction>;
    let forward: Entry = entry(b"vkGetInstanceProcAddr\0")?;
    unsafe { forward(instance, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDeviceProcAddr(
    device: *mut c_void,
    name: *const c_char,
) -> Option<VoidFunction> {
    type Entry = unsafe extern "system" fn(*mut c_void, *const c_char) -> Option<VoidFunction>;
    let forward: Entry = entry(b"vkGetDeviceProcAddr\0")?;
    unsafe { forward(device, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceFeatures2(
    physical_device: *mut c_void,
    features: *mut c_void,
) {
    type Entry = unsafe extern "system" fn(*mut c_void, *mut c_void);
    if let Some(forward) = entry::<Entry>(b"vkGetPhysicalDeviceFeatures2\0") {
        unsafe { forward(physical_device, features) }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCmdCopyBuffer(
    command_buffer: *mut c_void,
    source: u64,
    destination: u64,
    region_count: u32,
    regions: *const c_void,
) {
    type Entry = unsafe extern "system" fn(*mut c_void, u64, u64, u32, *const c_void);
    if let Some(forward) = entry::<Entry>(b"vkCmdCopyBuffer\0") {
        unsafe { forward(command_buffer, source, destination, region_count, regions) }
    }
}
