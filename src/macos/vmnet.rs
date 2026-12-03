//! A network of the VM's own, on a subnet podbag chooses (vmnet, macOS 26 and later).
//!
//! macOS gives every VM with a NAT attachment one shared network, by default
//! 192.168.64.0/24. macOS 26 keeps that subnet even when the Mac's own network has it,
//! and then the VM cannot reach the internet. A vmnet network with another subnet avoids
//! this, and needs only the virtualization entitlement podbag already has.
//!
//! The functions exist only from macOS 26 on, so they are looked up when the program
//! runs: a link to them would stop podbag from starting on an older macOS.

use objc2::encode::{Encoding, RefEncode};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyClass;
use objc2_virtualization::VZNetworkDeviceAttachment;
use std::ffi::{CStr, c_void};
use std::net::Ipv4Addr;
use std::ptr::NonNull;

const FRAMEWORK: &CStr = c"/System/Library/Frameworks/vmnet.framework/vmnet";
const ATTACHMENT: &CStr = c"VZVmnetNetworkDeviceAttachment";
const VMNET_SHARED_MODE: u32 = 1001;
const VMNET_SUCCESS: u32 = 1000;

/// `struct vmnet_network`, which only vmnet looks into.
#[repr(C)]
struct Opaque {
    _private: [u8; 0],
}

// SAFETY: the type `vmnet_network_ref` points to, as Objective-C encodes it.
unsafe impl RefEncode for Opaque {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("vmnet_network", &[]));
}

type Create = unsafe extern "C" fn(u32, *mut u32) -> *mut c_void;
type SetSubnet =
    unsafe extern "C" fn(*mut c_void, *const libc::in_addr, *const libc::in_addr) -> u32;
type Make = unsafe extern "C" fn(*mut c_void, *mut u32) -> *mut c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

struct Api {
    configuration_create: Create,
    set_ipv4_subnet: SetSubnet,
    network_create: Make,
}

fn api() -> Option<Api> {
    // SAFETY: dlopen and dlsym with constant, NUL-terminated names; the symbols, when
    // present, have the signatures of vmnet.h (macOS 26 SDK).
    unsafe {
        let lib = libc::dlopen(FRAMEWORK.as_ptr(), libc::RTLD_LAZY);
        if lib.is_null() {
            return None;
        }
        let find = |name: &CStr| {
            let symbol = libc::dlsym(lib, name.as_ptr());
            (!symbol.is_null()).then_some(symbol)
        };
        Some(Api {
            configuration_create: std::mem::transmute::<*mut c_void, Create>(find(
                c"vmnet_network_configuration_create",
            )?),
            set_ipv4_subnet: std::mem::transmute::<*mut c_void, SetSubnet>(find(
                c"vmnet_network_configuration_set_ipv4_subnet",
            )?),
            network_create: std::mem::transmute::<*mut c_void, Make>(find(
                c"vmnet_network_create",
            )?),
        })
    }
}

/// How every refusal of a network by vmnet starts.
const REFUSED: &str = "vmnet refused";

/// Whether a VM did not start because vmnet refused its network (another VM may have the
/// subnet).
pub fn refused(why: &str) -> bool {
    why.starts_with(REFUSED)
}

/// Whether this macOS can give the VM a network of its own.
pub fn available() -> bool {
    AnyClass::get(ATTACHMENT).is_some() && api().is_some()
}

/// A vmnet network. It keeps its subnet reserved while it lives.
pub struct Network(NonNull<c_void>);

// SAFETY: a reference-counted object that is only handed to the VM's configuration and
// released; vmnet's own calls on it are thread-safe.
unsafe impl Send for Network {}
// SAFETY: as above.
unsafe impl Sync for Network {}

impl Drop for Network {
    fn drop(&mut self) {
        // SAFETY: the one reference `vmnet_network_create` returned.
        unsafe { CFRelease(self.0.as_ptr()) };
    }
}

impl Network {
    /// A network with NAT, DHCP and DNS on `subnet`/`prefix`.
    pub fn create(subnet: Ipv4Addr, prefix: u8) -> Result<Network, String> {
        let api = api().ok_or("this macOS has no VM networks with a chosen subnet")?;
        let address = |bits: u32| libc::in_addr {
            s_addr: bits.to_be(),
        };
        // vmnet names a network by the Mac's address in it, the first after the subnet's
        // own: with the subnet's address, the VM's interface never starts.
        let (gateway, mask) = (
            address(u32::from(subnet) + 1),
            address(crate::vm::network::mask(prefix)),
        );
        let mut status = VMNET_SUCCESS;
        // SAFETY: the calls of vmnet.h, with the configuration released after use.
        unsafe {
            let config = (api.configuration_create)(VMNET_SHARED_MODE, &mut status);
            if config.is_null() {
                return Err(format!("{REFUSED} a network configuration ({status})"));
            }
            let set = (api.set_ipv4_subnet)(config, &gateway, &mask);
            let network = if set == VMNET_SUCCESS {
                (api.network_create)(config, &mut status)
            } else {
                status = set;
                std::ptr::null_mut()
            };
            CFRelease(config);
            NonNull::new(network)
                .map(Network)
                .ok_or_else(|| format!("{REFUSED} the network {subnet}/{prefix} ({status})"))
        }
    }

    /// The attachment that puts a VM's network device on this network.
    pub fn attachment(&self) -> Result<Retained<VZNetworkDeviceAttachment>, String> {
        let class =
            AnyClass::get(ATTACHMENT).ok_or("this macOS has no VZVmnetNetworkDeviceAttachment")?;
        let network: *mut Opaque = self.0.as_ptr().cast();
        // SAFETY: `initWithNetwork:` of a class that is a VZNetworkDeviceAttachment; the
        // attachment keeps its own reference to the network.
        unsafe {
            let empty: Allocated<VZNetworkDeviceAttachment> = objc2::msg_send![class, alloc];
            let made: Option<Retained<VZNetworkDeviceAttachment>> =
                objc2::msg_send![empty, initWithNetwork: network];
            made.ok_or_else(|| "the VM network attachment was not made".to_string())
        }
    }
}
