#![deny(unsafe_op_in_unsafe_fn)]

use std::{env, error::Error, io, process};

const INPUT_SOURCE_VCP: u8 = 0x60;

#[derive(Clone, Copy)]
struct InputSource {
    code: u8,
    name: &'static str,
}

impl InputSource {
    fn parse(value: &str) -> Result<Self, String> {
        match value.to_ascii_lowercase().as_str() {
            "hdmi1" => Ok(Self {
                code: 0x11,
                name: "HDMI 1",
            }),
            "hdmi2" => Ok(Self {
                code: 0x12,
                name: "HDMI 2",
            }),
            "usb-c" | "usbc" => Ok(Self {
                code: 0x1b,
                name: "USB-C",
            }),
            _ => Err(format!(
                "unsupported input {value:?}; choose hdmi1, hdmi2, or usb-c"
            )),
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let Some(source_arg) = args.next() else {
        print_usage();
        return Ok(());
    };

    if source_arg == "--help" || source_arg == "-h" {
        print_usage();
        return Ok(());
    }

    let (watch, input_arg) = if source_arg == "watch" {
        (true, args.next())
    } else {
        (false, Some(source_arg))
    };
    let Some(input_arg) = input_arg else {
        print_usage();
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "missing input source").into());
    };
    if args.next().is_some() {
        print_usage();
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too many arguments").into());
    }

    let source = InputSource::parse(&input_arg)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;

    #[cfg(target_os = "linux")]
    let count = if watch {
        platform::watch_bolt_receiver(source.code)?
    } else {
        platform::switch_all(source.code)?
    };

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    let count = if watch {
        platform::watch_bolt_receiver(source.code)?
    } else {
        platform::switch_all(source.code)?
    };

    #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
    return Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this macOS build supports Apple Silicon only",
    )
    .into());

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    return Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "supported platforms are Ubuntu/Linux and Apple Silicon macOS",
    )
    .into());

    #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
    {
        if watch {
            println!(
                "Watching for the Logitech Bolt receiver; each attach selects {} on the external displays.",
                source.name
            );
        } else {
            println!(
                "Sent VCP 0x{INPUT_SOURCE_VCP:02x} value 0x{:02x} ({}) to {count} display endpoint(s).",
                source.code, source.name
            );
            println!("A monitor may ignore the command if DDC/CI is disabled or the input value is unsupported.");
        }
    }

    Ok(())
}

fn print_usage() {
    eprintln!(
        "Usage:\n\
         monitor-switch <hdmi1|hdmi2|usb-c>\n\
         monitor-switch watch <hdmi1|hdmi2|usb-c>\n\
         The watch mode listens for the Logitech Bolt receiver (046d:c548)."
    );
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::{
        collections::BTreeSet,
        ffi::{c_int, c_ulong, c_void},
        fs::{self, File, OpenOptions},
        os::fd::{AsRawFd, FromRawFd},
        path::PathBuf,
        thread,
        time::{Duration, Instant},
    };

    const I2C_RDWR: c_ulong = 0x0707;
    const I2C_M_RD: u16 = 0x0001;
    const DDC_I2C_ADDRESS: u16 = 0x37;
    const EDID_I2C_ADDRESS: u16 = 0x50;
    const EDID_LENGTH: usize = 128;
    const EDID_HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
    const LOGITECH_VENDOR_ID: &str = "046d";
    const LOGITECH_BOLT_RECEIVER_PRODUCT_ID: &str = "c548";
    const AF_NETLINK: c_int = 16;
    const SOCK_DGRAM: c_int = 2;
    const SOCK_CLOEXEC: c_int = 0x8_0000;
    const NETLINK_KOBJECT_UEVENT: c_int = 15;

    #[repr(C)]
    struct SockAddrNl {
        family: u16,
        pad: u16,
        pid: u32,
        groups: u32,
    }

    #[repr(C)]
    struct I2cMessage {
        address: u16,
        flags: u16,
        length: u16,
        buffer: *mut u8,
    }

    #[repr(C)]
    struct I2cTransfer {
        messages: *mut I2cMessage,
        count: u32,
    }

    unsafe extern "C" {
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        fn socket(domain: c_int, socket_type: c_int, protocol: c_int) -> c_int;
        fn bind(fd: c_int, address: *const c_void, address_length: u32) -> c_int;
        fn recv(fd: c_int, buffer: *mut c_void, length: usize, flags: c_int) -> isize;
    }

    pub(super) fn watch_bolt_receiver(input: u8) -> io::Result<usize> {
        // SAFETY: the arguments select a datagram netlink socket; a successful result is an owned fd.
        let descriptor = unsafe {
            socket(
                AF_NETLINK,
                SOCK_DGRAM | SOCK_CLOEXEC,
                NETLINK_KOBJECT_UEVENT,
            )
        };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `socket` returned a new owned file descriptor.
        let socket_file = unsafe { File::from_raw_fd(descriptor) };
        let address = SockAddrNl {
            family: AF_NETLINK as u16,
            pad: 0,
            pid: 0,
            groups: 1,
        };
        // SAFETY: the address is a live C-layout sockaddr_nl of the correct size.
        let bound = unsafe {
            bind(
                socket_file.as_raw_fd(),
                &address as *const SockAddrNl as *const c_void,
                std::mem::size_of::<SockAddrNl>() as u32,
            )
        };
        if bound < 0 {
            return Err(io::Error::last_os_error());
        }

        println!("watching USB hotplug events for Logitech Bolt receiver 046d:c548");
        let mut last_trigger = None;
        if bolt_receiver_is_present()? {
            trigger_switch(input);
            last_trigger = Some(Instant::now());
        }

        let mut event = [0u8; 8192];
        loop {
            // SAFETY: `event` is writable for the supplied length and the socket remains open.
            let received = unsafe {
                recv(
                    socket_file.as_raw_fd(),
                    event.as_mut_ptr() as *mut c_void,
                    event.len(),
                    0,
                )
            };
            if received < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if !is_bolt_add_event(&event[..received as usize]) {
                continue;
            }
            if last_trigger.is_some_and(|last: Instant| last.elapsed() < Duration::from_secs(2)) {
                continue;
            }

            trigger_switch(input);
            last_trigger = Some(Instant::now());
        }
    }

    fn bolt_receiver_is_present() -> io::Result<bool> {
        for entry in fs::read_dir("/sys/bus/usb/devices")? {
            let path = entry?.path();
            let vendor = fs::read_to_string(path.join("idVendor"));
            let product = fs::read_to_string(path.join("idProduct"));
            if vendor.is_ok_and(|id| id.trim().eq_ignore_ascii_case(LOGITECH_VENDOR_ID))
                && product.is_ok_and(|id| {
                    id.trim()
                        .eq_ignore_ascii_case(LOGITECH_BOLT_RECEIVER_PRODUCT_ID)
                })
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn is_bolt_add_event(event: &[u8]) -> bool {
        let fields = event
            .split(|byte| *byte == 0)
            .filter_map(|field| std::str::from_utf8(field).ok());
        let mut action_add = false;
        let mut subsystem_usb = false;
        let mut device_type = false;
        let mut product_match = false;
        for field in fields {
            action_add |= field == "ACTION=add";
            subsystem_usb |= field == "SUBSYSTEM=usb";
            device_type |= field == "DEVTYPE=usb_device";
            if let Some(product) = field.strip_prefix("PRODUCT=") {
                let mut ids = product.split('/');
                product_match = ids.next().is_some_and(|id| id.eq_ignore_ascii_case("46d"))
                    && ids.next().is_some_and(|id| id.eq_ignore_ascii_case("c548"));
            }
        }
        action_add && subsystem_usb && device_type && product_match
    }

    fn trigger_switch(input: u8) {
        thread::sleep(Duration::from_millis(600));
        match switch_all(input) {
            Ok(count) => println!(
                "receiver attach: sent input value 0x{input:02x} to {count} display endpoint(s)"
            ),
            Err(error) => eprintln!("receiver attach: {error}"),
        }
    }

    pub(super) fn switch_all(input: u8) -> io::Result<usize> {
        let buses = external_display_bus_numbers()?;
        if buses.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no connected external DRM display with an exposed DDC adapter was found",
            ));
        }

        let mut found = 0usize;
        let mut sent = 0usize;
        let mut failures = Vec::new();
        let mut permission_failures = 0usize;

        for bus in buses {
            let path = PathBuf::from(format!("/dev/i2c-{bus}"));
            let file = match OpenOptions::new().read(true).write(true).open(&path) {
                Ok(file) => file,
                Err(error) => {
                    if error.kind() == io::ErrorKind::PermissionDenied {
                        permission_failures += 1;
                    }
                    continue;
                }
            };

            match read_monitor_edid(&file) {
                Ok(Some(_)) => found += 1,
                Ok(None) | Err(_) => continue,
            }

            match write_input_source(&file, input) {
                Ok(()) => {
                    sent += 1;
                    println!("sent input value 0x{input:02x} via {}", path.display());
                    thread::sleep(Duration::from_millis(40));
                }
                Err(error) => failures.push(format!("{}: {error}", path.display())),
            }
        }

        if found == 0 {
            let detail = if permission_failures > 0 {
                "No accessible external display EDID was found. Check the i2c-dev module and /dev/i2c-* permissions."
            } else {
                "No external display EDID was found on its DRM-mapped I2C adapter. Check the connection and DDC support."
            };
            return Err(io::Error::new(io::ErrorKind::NotFound, detail));
        }
        if !failures.is_empty() {
            return Err(io::Error::other(format!(
                "sent to {sent} of {found} detected display endpoint(s); {} write(s) failed: {}",
                failures.len(),
                failures.join("; ")
            )));
        }

        Ok(sent)
    }

    fn external_display_bus_numbers() -> io::Result<Vec<u32>> {
        let mut buses = BTreeSet::new();
        for entry in fs::read_dir("/sys/class/drm")? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some((card, connector)) = name.split_once('-') else {
                continue;
            };
            if !card.strip_prefix("card").is_some_and(|index| {
                !index.is_empty() && index.chars().all(|character| character.is_ascii_digit())
            }) || !is_external_connector(connector)
            {
                continue;
            }

            let connector_path = entry.path();
            let connected = fs::read_to_string(connector_path.join("status"))
                .is_ok_and(|status| status.trim() == "connected");
            if !connected {
                continue;
            }

            let Ok(ddc_path) = fs::canonicalize(connector_path.join("ddc")) else {
                continue;
            };
            let Some(number) = ddc_path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("i2c-"))
                .and_then(|number| number.parse::<u32>().ok())
            else {
                continue;
            };
            buses.insert(number);
        }
        Ok(buses.into_iter().collect())
    }

    fn is_external_connector(name: &str) -> bool {
        [
            "DP-",
            "HDMI-A-",
            "HDMI-B-",
            "DVI-I-",
            "DVI-D-",
            "DVI-A-",
            "VGA-",
            "USB-",
            "Composite-",
            "SVIDEO-",
            "Component-",
            "9PinDIN-",
            "TV-",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    }

    fn read_monitor_edid(file: &File) -> io::Result<Option<[u8; EDID_LENGTH]>> {
        let mut offset = [0u8];
        let mut edid = [0u8; EDID_LENGTH];
        let mut messages = [
            I2cMessage {
                address: EDID_I2C_ADDRESS,
                flags: 0,
                length: 1,
                buffer: offset.as_mut_ptr(),
            },
            I2cMessage {
                address: EDID_I2C_ADDRESS,
                flags: I2C_M_RD,
                length: EDID_LENGTH as u16,
                buffer: edid.as_mut_ptr(),
            },
        ];

        i2c_transfer(file, &mut messages)?;

        if edid[..EDID_HEADER.len()] != EDID_HEADER {
            return Ok(None);
        }
        if edid.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)) != 0 {
            return Ok(None);
        }
        Ok(Some(edid))
    }

    fn write_input_source(file: &File, input: u8) -> io::Result<()> {
        let mut packet = [0x51, 0x84, 0x03, INPUT_SOURCE_VCP, 0x00, input, 0x00];
        packet[6] = packet.iter().fold(0x6e, |checksum, byte| checksum ^ byte);

        let mut messages = [I2cMessage {
            address: DDC_I2C_ADDRESS,
            flags: 0,
            length: packet.len() as u16,
            buffer: packet.as_mut_ptr(),
        }];
        i2c_transfer(file, &mut messages)
    }

    fn i2c_transfer(file: &File, messages: &mut [I2cMessage]) -> io::Result<()> {
        let mut transfer = I2cTransfer {
            messages: messages.as_mut_ptr(),
            count: messages.len() as u32,
        };

        // SAFETY: `transfer` and every message buffer remain writable and live for the ioctl call;
        // the C-compatible structures match Linux's i2c-dev I2C_RDWR interface.
        let result = unsafe {
            ioctl(
                file.as_raw_fd(),
                I2C_RDWR,
                &mut transfer as *mut I2cTransfer as *mut c_void,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        if result as usize != messages.len() {
            return Err(io::Error::other(format!(
                "I2C transfer completed {result} of {} message(s)",
                messages.len()
            )));
        }
        Ok(())
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod platform {
    use super::*;
    use std::{
        ffi::{c_char, c_int, c_void, CStr, CString},
        ptr, thread,
        time::Duration,
    };

    type IoObject = u32;
    type CfTypeRef = *const c_void;
    type CfStringRef = *const c_void;
    type CfDictionaryRef = *const c_void;
    type CfMutableDictionaryRef = *mut c_void;
    type CfRunLoopRef = *mut c_void;
    type CfRunLoopSourceRef = *const c_void;
    type IoNotificationPortRef = *mut c_void;
    type IoAvCreateFn = unsafe extern "C" fn(*const c_void, IoObject) -> CfTypeRef;
    type IoAvWriteFn = unsafe extern "C" fn(CfTypeRef, u32, u32, *const u8, u32) -> i32;
    type IoServiceNotification = unsafe extern "C" fn(*mut c_void, IoObject);

    const RTLD_LAZY: c_int = 0x1;
    const UTF8_ENCODING: u32 = 0x0800_0100;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const c_char) -> CfMutableDictionaryRef;
        fn IOServiceGetMatchingServices(
            master_port: u32,
            matching: CfDictionaryRef,
            iterator: *mut IoObject,
        ) -> i32;
        fn IOIteratorNext(iterator: IoObject) -> IoObject;
        fn IOObjectRelease(object: IoObject) -> i32;
        fn IOServiceAddMatchingNotification(
            port: IoNotificationPortRef,
            notification_type: *const c_char,
            matching: CfDictionaryRef,
            callback: IoServiceNotification,
            refcon: *mut c_void,
            notification: *mut IoObject,
        ) -> i32;
        fn IONotificationPortCreate(master_port: u32) -> IoNotificationPortRef;
        fn IONotificationPortGetRunLoopSource(port: IoNotificationPortRef) -> CfRunLoopSourceRef;
        fn IONotificationPortDestroy(port: IoNotificationPortRef);
        fn IORegistryEntryCreateCFProperty(
            entry: IoObject,
            key: CfStringRef,
            allocator: *const c_void,
            options: u32,
        ) -> CfTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            string: *const c_char,
            encoding: u32,
        ) -> CfStringRef;
        fn CFStringGetTypeID() -> usize;
        fn CFGetTypeID(value: CfTypeRef) -> usize;
        fn CFStringGetCString(
            value: CfStringRef,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> u8;
        fn CFNumberCreate(
            allocator: *const c_void,
            number_type: isize,
            value: *const c_void,
        ) -> CfTypeRef;
        fn CFDictionarySetValue(
            dictionary: CfMutableDictionaryRef,
            key: CfTypeRef,
            value: CfTypeRef,
        );
        fn CFRelease(value: CfTypeRef);
        fn CFRunLoopGetCurrent() -> CfRunLoopRef;
        fn CFRunLoopAddSource(
            run_loop: CfRunLoopRef,
            source: CfRunLoopSourceRef,
            mode: CfStringRef,
        );
        fn CFRunLoopRun();

        static kCFRunLoopDefaultMode: CfStringRef;
    }

    #[link(name = "System")]
    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    struct CfOwned(CfTypeRef);

    impl Drop for CfOwned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: this wrapper owns a +1 Core Foundation reference.
                unsafe { CFRelease(self.0) };
            }
        }
    }

    struct IoOwned(IoObject);

    impl Drop for IoOwned {
        fn drop(&mut self) {
            if self.0 != 0 {
                // SAFETY: this wrapper owns an IOKit object reference returned by IOKit.
                unsafe { IOObjectRelease(self.0) };
            }
        }
    }

    struct DynamicLibrary(*mut c_void);

    impl Drop for DynamicLibrary {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle was returned by dlopen and remains live until this drop.
                unsafe { dlclose(self.0) };
            }
        }
    }

    struct IoNotificationPort(IoNotificationPortRef);

    impl Drop for IoNotificationPort {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: this wrapper owns the notification port returned by IONotificationPortCreate.
                unsafe { IONotificationPortDestroy(self.0) };
            }
        }
    }

    struct WatchContext {
        input: u8,
    }

    pub(super) fn watch_bolt_receiver(input: u8) -> io::Result<usize> {
        // SAFETY: master port 0 selects the system's default IOKit master port.
        let port = unsafe { IONotificationPortCreate(0) };
        if port.is_null() {
            return Err(io::Error::other(
                "IOKit could not create a USB notification port",
            ));
        }
        let port = IoNotificationPort(port);

        let vendor_key = cf_string("idVendor")?;
        let product_key = cf_string("idProduct")?;
        let vendor_id = 0x046d_i32;
        let product_id = 0xc548_i32;
        let vendor_number = cf_number(&vendor_id)?;
        let product_number = cf_number(&product_id)?;
        let service_class = CString::new("IOUSBHostDevice").expect("static class");
        // SAFETY: the service class name is a valid NUL-terminated string.
        let matching = unsafe { IOServiceMatching(service_class.as_ptr()) };
        if matching.is_null() {
            return Err(io::Error::other(
                "IOKit could not create a USB device query",
            ));
        }
        // SAFETY: `matching` is a live mutable IOKit dictionary; all keys and values are live CF objects.
        unsafe {
            CFDictionarySetValue(matching, vendor_key.0, vendor_number.0);
            CFDictionarySetValue(matching, product_key.0, product_number.0);
        }

        // SAFETY: `port` is a live IOKit notification port.
        let source = unsafe { IONotificationPortGetRunLoopSource(port.0) };
        if source.is_null() {
            // The matching dictionary has not yet been transferred to IOKit.
            // SAFETY: `matching` is a live +1 CF dictionary returned by IOServiceMatching.
            unsafe { CFRelease(matching) };
            return Err(io::Error::other(
                "IOKit could not create a USB run-loop source",
            ));
        }
        // SAFETY: CFRunLoopGetCurrent has no preconditions and returns the current thread's run loop.
        let run_loop = unsafe { CFRunLoopGetCurrent() };
        if run_loop.is_null() {
            // SAFETY: `matching` is a live +1 CF dictionary returned by IOServiceMatching.
            unsafe { CFRelease(matching) };
            return Err(io::Error::other(
                "Core Foundation could not get the current run loop",
            ));
        }
        // SAFETY: source belongs to the live notification port; mode is Core Foundation's static default mode.
        unsafe { CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode) };

        let first_match = CString::new("IOServiceFirstMatch").expect("static notification");
        let mut context = WatchContext { input };
        let mut iterator = 0;
        // SAFETY: the notification port and context stay live for the run loop; IOKit consumes matching.
        let result = unsafe {
            IOServiceAddMatchingNotification(
                port.0,
                first_match.as_ptr(),
                matching,
                bolt_receiver_added,
                &mut context as *mut WatchContext as *mut c_void,
                &mut iterator,
            )
        };
        if result != 0 {
            return Err(io::Error::other(format!(
                "IOKit USB notification registration failed with code {result}"
            )));
        }
        let iterator = IoOwned(iterator);

        println!("watching USB hotplug events for Logitech Bolt receiver 046d:c548");
        // Drain the initial iterator. This both triggers once when the receiver is already
        // connected and rearms IOKit's notification before the run loop starts.
        // SAFETY: the callback's refcon and iterator are live, and the callback drains the iterator.
        unsafe {
            bolt_receiver_added(&mut context as *mut WatchContext as *mut c_void, iterator.0)
        };
        // SAFETY: CFRunLoopRun blocks the current thread and uses the live source and callback above.
        unsafe { CFRunLoopRun() };
        Ok(0)
    }

    fn cf_string(value: &str) -> io::Result<CfOwned> {
        let value = CString::new(value).expect("static Core Foundation string");
        // SAFETY: the string is NUL-terminated and the returned string is +1 retained.
        let string =
            unsafe { CFStringCreateWithCString(ptr::null(), value.as_ptr(), UTF8_ENCODING) };
        if string.is_null() {
            return Err(io::Error::other(
                "Core Foundation could not create a string",
            ));
        }
        Ok(CfOwned(string))
    }

    fn cf_number(value: &i32) -> io::Result<CfOwned> {
        // kCFNumberSInt32Type is 3 in CoreFoundation's public CFNumberType enum.
        // SAFETY: value points to a live i32 matching the requested CFNumber type.
        let number =
            unsafe { CFNumberCreate(ptr::null(), 3_isize, value as *const i32 as *const c_void) };
        if number.is_null() {
            return Err(io::Error::other(
                "Core Foundation could not create a number",
            ));
        }
        Ok(CfOwned(number))
    }

    unsafe extern "C" fn bolt_receiver_added(refcon: *mut c_void, iterator: IoObject) {
        // SAFETY: IOKit calls this with the WatchContext pointer registered above; the context
        // remains on the stack until CFRunLoopRun returns.
        let Some(context) = (unsafe { refcon.cast::<WatchContext>().as_ref() }) else {
            return;
        };
        let mut matched = false;
        loop {
            // SAFETY: IOKit supplies a live notification iterator.
            let service = unsafe { IOIteratorNext(iterator) };
            if service == 0 {
                break;
            }
            let _service = IoOwned(service);
            matched = true;
        }
        if matched {
            thread::sleep(Duration::from_millis(600));
            match switch_all(context.input) {
                Ok(count) => println!(
                    "receiver attach: sent input value 0x{:02x} to {count} display endpoint(s)",
                    context.input
                ),
                Err(error) => eprintln!("receiver attach: {error}"),
            }
        }
    }

    pub(super) fn switch_all(input: u8) -> io::Result<usize> {
        let (library, create, write) = load_ioav_api()?;

        let service_name = CString::new("DCPAVServiceProxy").expect("static name");
        // SAFETY: IOKit accepts a NUL-terminated service class name and returns an owned matching dictionary.
        let matching = unsafe { IOServiceMatching(service_name.as_ptr()) };
        if matching.is_null() {
            return Err(io::Error::other(
                "IOKit could not create a display-service query",
            ));
        }

        let mut iterator = 0;
        // SAFETY: `matching` is an owned IOKit matching dictionary; IOKit consumes it and initializes iterator.
        let result = unsafe { IOServiceGetMatchingServices(0, matching, &mut iterator) };
        if result != 0 {
            return Err(io::Error::other(format!(
                "IOKit display enumeration failed with code {result}"
            )));
        }
        let iterator = IoOwned(iterator);

        let key_name = CString::new("Location").expect("static key");
        // SAFETY: a NUL-terminated UTF-8 string is passed to Core Foundation.
        let key =
            unsafe { CFStringCreateWithCString(ptr::null(), key_name.as_ptr(), UTF8_ENCODING) };
        if key.is_null() {
            return Err(io::Error::other("could not create the IOKit property key"));
        }
        let key = CfOwned(key);

        let mut endpoints = 0usize;
        let mut sent = 0usize;
        let mut failures = Vec::new();

        loop {
            // SAFETY: iterator is a live IOKit iterator; a zero result means enumeration is complete.
            let entry = unsafe { IOIteratorNext(iterator.0) };
            if entry == 0 {
                break;
            }
            let entry = IoOwned(entry);

            // SAFETY: entry and key are live IOKit/Core Foundation references; a non-null result is +1 retained.
            let location =
                unsafe { IORegistryEntryCreateCFProperty(entry.0, key.0, ptr::null(), 0) };
            if location.is_null() {
                continue;
            }
            let location = CfOwned(location);
            if !is_external_location(&location) {
                continue;
            }

            endpoints += 1;
            // SAFETY: the function pointer was resolved from a loaded Apple framework, and entry is live.
            let service = unsafe { create(ptr::null(), entry.0) };
            if service.is_null() {
                failures.push("could not open an external display DDC service".to_owned());
                continue;
            }
            let service = CfOwned(service);
            let mut packet = [0x84, 0x03, INPUT_SOURCE_VCP, 0x00, input, 0x00];
            packet[5] = packet.iter().fold(0x6e ^ 0x51, |sum, byte| sum ^ byte);

            // SAFETY: service is live; packet is an initialized buffer valid for its stated length.
            let result =
                unsafe { write(service.0, 0x37, 0x51, packet.as_ptr(), packet.len() as u32) };
            if result == 0 {
                sent += 1;
                println!("sent input value 0x{input:02x} to an external display");
                thread::sleep(Duration::from_millis(40));
            } else {
                failures.push(format!("display DDC write returned code {result}"));
            }
        }

        drop(key);
        drop(iterator);
        drop(library);

        if endpoints == 0 {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no external Apple Silicon DDC services were found; check the display connection and DDC/CI setting",
            ));
        }
        if !failures.is_empty() {
            return Err(io::Error::other(format!(
                "sent to {sent} of {endpoints} external DDC endpoint(s); {} write(s) failed: {}",
                failures.len(),
                failures.join("; ")
            )));
        }

        Ok(sent)
    }

    fn load_ioav_api() -> io::Result<(DynamicLibrary, IoAvCreateFn, IoAvWriteFn)> {
        // IOAVService is an undocumented Apple interface. Depending on the macOS release, its
        // symbols have been observed in CoreDisplay and IOKit, so try both system frameworks.
        let framework_paths = [
            "/System/Library/Frameworks/CoreDisplay.framework/CoreDisplay",
            "/System/Library/Frameworks/IOKit.framework/IOKit",
        ];
        let mut last_error = String::new();

        for path in framework_paths {
            let path = CString::new(path).expect("static framework path");
            // SAFETY: `path` is NUL-terminated and valid for this call.
            let handle = unsafe { dlopen(path.as_ptr(), RTLD_LAZY) };
            if handle.is_null() {
                last_error = format!("could not load {}", path.to_string_lossy());
                continue;
            }
            let library = DynamicLibrary(handle);

            let Some(create) = load_create_symbol(&library) else {
                last_error = format!(
                    "{} does not export IOAVServiceCreateWithService",
                    path.to_string_lossy()
                );
                continue;
            };
            let Some(write) = load_write_symbol(&library) else {
                last_error = format!(
                    "{} does not export IOAVServiceWriteI2C",
                    path.to_string_lossy()
                );
                continue;
            };

            return Ok((library, create, write));
        }

        Err(io::Error::other(format!(
            "could not resolve Apple IOAVService functions: {last_error}"
        )))
    }

    fn load_create_symbol(library: &DynamicLibrary) -> Option<IoAvCreateFn> {
        let name = CString::new("IOAVServiceCreateWithService").expect("static symbol name");
        // SAFETY: the handle is live and the symbol name is NUL-terminated.
        let symbol = unsafe { dlsym(library.0, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: this symbol has the declared C ABI signature on Apple Silicon macOS.
        Some(unsafe { std::mem::transmute::<*mut c_void, IoAvCreateFn>(symbol) })
    }

    fn load_write_symbol(library: &DynamicLibrary) -> Option<IoAvWriteFn> {
        let name = CString::new("IOAVServiceWriteI2C").expect("static symbol name");
        // SAFETY: the handle is live and the symbol name is NUL-terminated.
        let symbol = unsafe { dlsym(library.0, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: this symbol has the declared C ABI signature on Apple Silicon macOS.
        Some(unsafe { std::mem::transmute::<*mut c_void, IoAvWriteFn>(symbol) })
    }

    fn is_external_location(value: &CfOwned) -> bool {
        // SAFETY: `value` is an owned CFType returned by IOKit and these functions accept CFTypeRefs.
        let is_string = unsafe { CFGetTypeID(value.0) == CFStringGetTypeID() };
        if !is_string {
            return false;
        }

        let mut buffer = [0 as c_char; 32];
        // SAFETY: value is a CFString; buffer is writable and its capacity is supplied correctly.
        let converted = unsafe {
            CFStringGetCString(
                value.0,
                buffer.as_mut_ptr(),
                buffer.len() as isize,
                UTF8_ENCODING,
            )
        };
        if converted == 0 {
            return false;
        }
        // SAFETY: CFStringGetCString writes a NUL terminator when it returns nonzero.
        unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes() == b"External"
    }
}
