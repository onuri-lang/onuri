//! A test-only Vulkan compute host (ADR-0025 decision 4): hand-written FFI declarations for
//! the Vulkan loader `libvulkan.so.1`, opened with `dlopen`; no crates. Test code only, never
//! part of the toolchain or of a shipped program (CONSTITUTION 2.5).
//!
//! Struct layouts follow the Vulkan 1.2 headers (`vulkan_core.h`) on x86-64: dispatchable
//! handles are pointers, non-dispatchable handles are `u64`.

#![allow(non_snake_case, clippy::upper_case_acronyms, dead_code)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::{null, null_mut};

type VkResult = i32;
type Handle = *mut c_void; // dispatchable
type NdHandle = u64; // non-dispatchable

unsafe extern "C" {
    fn dlopen(file: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: i32 = 2;

type PfnVoid = unsafe extern "C" fn();
type GetInstanceProcAddr = unsafe extern "C" fn(Handle, *const c_char) -> Option<PfnVoid>;

const API_1_2: u32 = (1 << 22) | (2 << 12);

// VkStructureType values.
const ST_APPLICATION_INFO: u32 = 0;
const ST_INSTANCE_CREATE_INFO: u32 = 1;
const ST_DEVICE_QUEUE_CREATE_INFO: u32 = 2;
const ST_DEVICE_CREATE_INFO: u32 = 3;
const ST_SUBMIT_INFO: u32 = 4;
const ST_MEMORY_ALLOCATE_INFO: u32 = 5;
const ST_FENCE_CREATE_INFO: u32 = 8;
const ST_BUFFER_CREATE_INFO: u32 = 12;
const ST_SHADER_MODULE_CREATE_INFO: u32 = 16;
const ST_PIPELINE_SHADER_STAGE_CREATE_INFO: u32 = 18;
const ST_COMPUTE_PIPELINE_CREATE_INFO: u32 = 29;
const ST_PIPELINE_LAYOUT_CREATE_INFO: u32 = 30;
const ST_DESCRIPTOR_SET_LAYOUT_CREATE_INFO: u32 = 32;
const ST_DESCRIPTOR_POOL_CREATE_INFO: u32 = 33;
const ST_DESCRIPTOR_SET_ALLOCATE_INFO: u32 = 34;
const ST_WRITE_DESCRIPTOR_SET: u32 = 35;
const ST_COMMAND_POOL_CREATE_INFO: u32 = 39;
const ST_COMMAND_BUFFER_ALLOCATE_INFO: u32 = 40;
const ST_COMMAND_BUFFER_BEGIN_INFO: u32 = 42;
const ST_MEMORY_BARRIER: u32 = 46;
const ST_PHYSICAL_DEVICE_FEATURES_2: u32 = 1000059000;
const ST_PHYSICAL_DEVICE_PROPERTIES_2: u32 = 1000059001;
const ST_PHYSICAL_DEVICE_DRIVER_PROPERTIES: u32 = 1000196000;
const ST_PHYSICAL_DEVICE_FLOAT_CONTROLS_PROPERTIES: u32 = 1000197000;
const ST_PHYSICAL_DEVICE_SHADER_ATOMIC_FLOAT_FEATURES_EXT: u32 = 1000260000;

#[repr(C)]
struct ApplicationInfo {
    sType: u32,
    pNext: *const c_void,
    pApplicationName: *const c_char,
    applicationVersion: u32,
    pEngineName: *const c_char,
    engineVersion: u32,
    apiVersion: u32,
}
#[repr(C)]
struct InstanceCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    pApplicationInfo: *const ApplicationInfo,
    enabledLayerCount: u32,
    ppEnabledLayerNames: *const *const c_char,
    enabledExtensionCount: u32,
    ppEnabledExtensionNames: *const *const c_char,
}
#[repr(C)]
struct PhysicalDeviceProperties2 {
    sType: u32,
    pNext: *mut c_void,
    /// `VkPhysicalDeviceProperties` (824 bytes): apiVersion, driverVersion, vendorID,
    /// deviceID, deviceType, deviceName[256], ...
    props: [u64; 128],
}
#[repr(C)]
struct DriverProperties {
    sType: u32,
    pNext: *mut c_void,
    driverID: u32,
    driverName: [c_char; 256],
    driverInfo: [c_char; 256],
    conformanceVersion: [u8; 4],
}
#[repr(C)]
struct FloatControlsProperties {
    sType: u32,
    pNext: *mut c_void,
    denormBehaviorIndependence: u32,
    roundingModeIndependence: u32,
    /// SignedZeroInfNanPreserve 16/32/64, DenormPreserve 16/32/64, DenormFlushToZero
    /// 16/32/64, RoundingModeRTE 16/32/64, RoundingModeRTZ 16/32/64.
    bits: [u32; 15],
}
#[repr(C)]
struct PhysicalDeviceFeatures2 {
    sType: u32,
    pNext: *mut c_void,
    features: [u32; 55],
}
#[repr(C)]
struct AtomicFloatFeatures {
    sType: u32,
    pNext: *mut c_void,
    /// shaderBufferFloat32Atomics, shaderBufferFloat32AtomicAdd, ...
    bits: [u32; 12],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct QueueFamilyProperties {
    queueFlags: u32,
    queueCount: u32,
    timestampValidBits: u32,
    granularity: [u32; 3],
}
#[repr(C)]
struct DeviceQueueCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    queueFamilyIndex: u32,
    queueCount: u32,
    pQueuePriorities: *const f32,
}
#[repr(C)]
struct DeviceCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    queueCreateInfoCount: u32,
    pQueueCreateInfos: *const DeviceQueueCreateInfo,
    enabledLayerCount: u32,
    ppEnabledLayerNames: *const *const c_char,
    enabledExtensionCount: u32,
    ppEnabledExtensionNames: *const *const c_char,
    pEnabledFeatures: *const c_void,
}
#[repr(C)]
struct BufferCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    size: u64,
    usage: u32,
    sharingMode: u32,
    queueFamilyIndexCount: u32,
    pQueueFamilyIndices: *const u32,
}
#[repr(C)]
#[derive(Default)]
struct MemoryRequirements {
    size: u64,
    alignment: u64,
    memoryTypeBits: u32,
}
#[repr(C)]
struct MemoryProperties {
    memoryTypeCount: u32,
    /// (propertyFlags, heapIndex) pairs
    memoryTypes: [[u32; 2]; 32],
    memoryHeapCount: u32,
    memoryHeaps: [[u64; 2]; 16],
}
#[repr(C)]
struct MemoryAllocateInfo {
    sType: u32,
    pNext: *const c_void,
    allocationSize: u64,
    memoryTypeIndex: u32,
}
#[repr(C)]
struct ShaderModuleCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    codeSize: usize,
    pCode: *const u32,
}
#[repr(C)]
struct DescriptorSetLayoutBinding {
    binding: u32,
    descriptorType: u32,
    descriptorCount: u32,
    stageFlags: u32,
    pImmutableSamplers: *const c_void,
}
#[repr(C)]
struct DescriptorSetLayoutCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    bindingCount: u32,
    pBindings: *const DescriptorSetLayoutBinding,
}
#[repr(C)]
struct PushConstantRange {
    stageFlags: u32,
    offset: u32,
    size: u32,
}
#[repr(C)]
struct PipelineLayoutCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    setLayoutCount: u32,
    pSetLayouts: *const NdHandle,
    pushConstantRangeCount: u32,
    pPushConstantRanges: *const PushConstantRange,
}
#[repr(C)]
struct PipelineShaderStageCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    stage: u32,
    module: NdHandle,
    pName: *const c_char,
    pSpecializationInfo: *const c_void,
}
#[repr(C)]
struct ComputePipelineCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    stage: PipelineShaderStageCreateInfo,
    layout: NdHandle,
    basePipelineHandle: NdHandle,
    basePipelineIndex: i32,
}
#[repr(C)]
struct DescriptorPoolSize {
    ty: u32,
    descriptorCount: u32,
}
#[repr(C)]
struct DescriptorPoolCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    maxSets: u32,
    poolSizeCount: u32,
    pPoolSizes: *const DescriptorPoolSize,
}
#[repr(C)]
struct DescriptorSetAllocateInfo {
    sType: u32,
    pNext: *const c_void,
    descriptorPool: NdHandle,
    descriptorSetCount: u32,
    pSetLayouts: *const NdHandle,
}
#[repr(C)]
struct DescriptorBufferInfo {
    buffer: NdHandle,
    offset: u64,
    range: u64,
}
#[repr(C)]
struct WriteDescriptorSet {
    sType: u32,
    pNext: *const c_void,
    dstSet: NdHandle,
    dstBinding: u32,
    dstArrayElement: u32,
    descriptorCount: u32,
    descriptorType: u32,
    pImageInfo: *const c_void,
    pBufferInfo: *const DescriptorBufferInfo,
    pTexelBufferView: *const c_void,
}
#[repr(C)]
struct CommandPoolCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    queueFamilyIndex: u32,
}
#[repr(C)]
struct CommandBufferAllocateInfo {
    sType: u32,
    pNext: *const c_void,
    commandPool: NdHandle,
    level: u32,
    commandBufferCount: u32,
}
#[repr(C)]
struct CommandBufferBeginInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
    pInheritanceInfo: *const c_void,
}
#[repr(C)]
struct MemoryBarrier {
    sType: u32,
    pNext: *const c_void,
    srcAccessMask: u32,
    dstAccessMask: u32,
}
#[repr(C)]
struct SubmitInfo {
    sType: u32,
    pNext: *const c_void,
    waitSemaphoreCount: u32,
    pWaitSemaphores: *const NdHandle,
    pWaitDstStageMask: *const u32,
    commandBufferCount: u32,
    pCommandBuffers: *const Handle,
    signalSemaphoreCount: u32,
    pSignalSemaphores: *const NdHandle,
}
#[repr(C)]
struct FenceCreateInfo {
    sType: u32,
    pNext: *const c_void,
    flags: u32,
}

const DESCRIPTOR_STORAGE_BUFFER: u32 = 7;
const STAGE_COMPUTE: u32 = 0x20;
const BIND_POINT_COMPUTE: u32 = 1;
const BUFFER_USAGE_STORAGE: u32 = 0x20;
const MEM_HOST_VISIBLE: u32 = 0x2;
const MEM_HOST_COHERENT: u32 = 0x4;
const QUEUE_COMPUTE: u32 = 0x2;
const PIPE_STAGE_COMPUTE_SHADER: u32 = 0x800;
const PIPE_STAGE_HOST: u32 = 0x4000;
const ACCESS_SHADER_WRITE: u32 = 0x40;
const ACCESS_HOST_READ: u32 = 0x2000;

macro_rules! fns {
    ($($name:ident : fn($($a:ty),*) $(-> $r:ty)?;)*) => {
        #[derive(Clone, Copy)]
        struct Fns { $($name: unsafe extern "C" fn($($a),*) $(-> $r)?,)* }
        impl Fns {
            unsafe fn load(gipa: GetInstanceProcAddr, inst: Handle) -> Result<Fns, String> {
                Ok(Fns { $($name: {
                    let n = CString::new(stringify!($name)).unwrap();
                    let p = unsafe { gipa(inst, n.as_ptr()) }
                        .ok_or_else(|| format!("{} not found", stringify!($name)))?;
                    unsafe { std::mem::transmute::<PfnVoid, unsafe extern "C" fn($($a),*) $(-> $r)?>(p) }
                },)* })
            }
        }
    };
}

fns! {
    vkDestroyInstance: fn(Handle, *const c_void);
    vkEnumeratePhysicalDevices: fn(Handle, *mut u32, *mut Handle) -> VkResult;
    vkGetPhysicalDeviceProperties2: fn(Handle, *mut PhysicalDeviceProperties2);
    vkGetPhysicalDeviceFeatures2: fn(Handle, *mut PhysicalDeviceFeatures2);
    vkGetPhysicalDeviceQueueFamilyProperties: fn(Handle, *mut u32, *mut QueueFamilyProperties);
    vkGetPhysicalDeviceMemoryProperties: fn(Handle, *mut MemoryProperties);
    vkCreateDevice: fn(Handle, *const DeviceCreateInfo, *const c_void, *mut Handle) -> VkResult;
    vkDestroyDevice: fn(Handle, *const c_void);
    vkGetDeviceQueue: fn(Handle, u32, u32, *mut Handle);
    vkCreateBuffer: fn(Handle, *const BufferCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyBuffer: fn(Handle, NdHandle, *const c_void);
    vkGetBufferMemoryRequirements: fn(Handle, NdHandle, *mut MemoryRequirements);
    vkAllocateMemory: fn(Handle, *const MemoryAllocateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkFreeMemory: fn(Handle, NdHandle, *const c_void);
    vkBindBufferMemory: fn(Handle, NdHandle, NdHandle, u64) -> VkResult;
    vkMapMemory: fn(Handle, NdHandle, u64, u64, u32, *mut *mut c_void) -> VkResult;
    vkUnmapMemory: fn(Handle, NdHandle);
    vkCreateShaderModule: fn(Handle, *const ShaderModuleCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyShaderModule: fn(Handle, NdHandle, *const c_void);
    vkCreateDescriptorSetLayout: fn(Handle, *const DescriptorSetLayoutCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyDescriptorSetLayout: fn(Handle, NdHandle, *const c_void);
    vkCreatePipelineLayout: fn(Handle, *const PipelineLayoutCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyPipelineLayout: fn(Handle, NdHandle, *const c_void);
    vkCreateComputePipelines: fn(Handle, NdHandle, u32, *const ComputePipelineCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyPipeline: fn(Handle, NdHandle, *const c_void);
    vkCreateDescriptorPool: fn(Handle, *const DescriptorPoolCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyDescriptorPool: fn(Handle, NdHandle, *const c_void);
    vkAllocateDescriptorSets: fn(Handle, *const DescriptorSetAllocateInfo, *mut NdHandle) -> VkResult;
    vkUpdateDescriptorSets: fn(Handle, u32, *const WriteDescriptorSet, u32, *const c_void);
    vkCreateCommandPool: fn(Handle, *const CommandPoolCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyCommandPool: fn(Handle, NdHandle, *const c_void);
    vkAllocateCommandBuffers: fn(Handle, *const CommandBufferAllocateInfo, *mut Handle) -> VkResult;
    vkBeginCommandBuffer: fn(Handle, *const CommandBufferBeginInfo) -> VkResult;
    vkEndCommandBuffer: fn(Handle) -> VkResult;
    vkCmdBindPipeline: fn(Handle, u32, NdHandle);
    vkCmdBindDescriptorSets: fn(Handle, u32, NdHandle, u32, u32, *const NdHandle, u32, *const u32);
    vkCmdPushConstants: fn(Handle, NdHandle, u32, u32, u32, *const c_void);
    vkCmdDispatch: fn(Handle, u32, u32, u32);
    vkCmdPipelineBarrier: fn(Handle, u32, u32, u32, u32, *const MemoryBarrier, u32, *const c_void, u32, *const c_void);
    vkCreateFence: fn(Handle, *const FenceCreateInfo, *const c_void, *mut NdHandle) -> VkResult;
    vkDestroyFence: fn(Handle, NdHandle, *const c_void);
    vkQueueSubmit: fn(Handle, u32, *const SubmitInfo, NdHandle) -> VkResult;
    vkWaitForFences: fn(Handle, u32, *const NdHandle, u32, u64) -> VkResult;
}

fn ok(r: VkResult, what: &str) -> Result<(), String> {
    if r == 0 {
        Ok(())
    } else {
        Err(format!("{what} failed: VkResult {r}"))
    }
}

/// What the device reports (ADR-0025 decision 8's record).
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub api_version: String,
    pub driver_version_raw: u32,
    pub driver_name: String,
    pub driver_info: String,
    pub signed_zero_inf_nan_preserve_f32: bool,
    pub rounding_mode_rte_f32: bool,
    pub denorm_preserve_f32: bool,
    pub buffer_float32_atomic_add: bool,
}

impl DeviceInfo {
    /// The float kernels' requirement (ADR-0025 decision 5).
    pub fn float_ok(&self) -> bool {
        self.signed_zero_inf_nan_preserve_f32 && self.rounding_mode_rte_f32
    }
}

pub struct Vk {
    f: Fns,
    instance: Handle,
    phys: Handle,
    device: Handle,
    queue: Handle,
    family: u32,
    mem_props: MemoryProperties,
    pub info: DeviceInfo,
}

fn cstr(b: &[c_char]) -> String {
    unsafe { CStr::from_ptr(b.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

/// A kernel argument: a storage buffer of 32-bit words (read back after the run), or a
/// scalar push constant.
pub enum Arg {
    Buf(Vec<u32>),
    Scalar(u32),
}

impl Vk {
    /// Opens the loader and the first physical device. The ICD is the loader's choice; tests
    /// set `VK_DRIVER_FILES` to select one.
    pub fn new() -> Result<Vk, String> {
        unsafe {
            let lib = dlopen(c"libvulkan.so.1".as_ptr(), RTLD_NOW);
            if lib.is_null() {
                return Err(format!(
                    "dlopen libvulkan.so.1: {}",
                    CStr::from_ptr(dlerror()).to_string_lossy()
                ));
            }
            let g = dlsym(lib, c"vkGetInstanceProcAddr".as_ptr());
            if g.is_null() {
                return Err("vkGetInstanceProcAddr not found".into());
            }
            let gipa: GetInstanceProcAddr = std::mem::transmute(g);
            let create =
                gipa(null_mut(), c"vkCreateInstance".as_ptr()).ok_or("vkCreateInstance")?;
            let create: unsafe extern "C" fn(
                *const InstanceCreateInfo,
                *const c_void,
                *mut Handle,
            ) -> VkResult = std::mem::transmute(create);
            let app = ApplicationInfo {
                sType: ST_APPLICATION_INFO,
                pNext: null(),
                pApplicationName: c"cg-spirv tests".as_ptr(),
                applicationVersion: 0,
                pEngineName: c"onuri".as_ptr(),
                engineVersion: 0,
                apiVersion: API_1_2,
            };
            let ici = InstanceCreateInfo {
                sType: ST_INSTANCE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                pApplicationInfo: &app,
                enabledLayerCount: 0,
                ppEnabledLayerNames: null(),
                enabledExtensionCount: 0,
                ppEnabledExtensionNames: null(),
            };
            let mut instance = null_mut();
            ok(create(&ici, null(), &mut instance), "vkCreateInstance")?;
            let f = Fns::load(gipa, instance)?;
            let mut n = 0u32;
            ok(
                (f.vkEnumeratePhysicalDevices)(instance, &mut n, null_mut()),
                "enumerate",
            )?;
            if n == 0 {
                return Err("no Vulkan physical device".into());
            }
            let mut devs = vec![null_mut(); n as usize];
            ok(
                (f.vkEnumeratePhysicalDevices)(instance, &mut n, devs.as_mut_ptr()),
                "enumerate",
            )?;
            let phys = devs[0];

            let mut fc = FloatControlsProperties {
                sType: ST_PHYSICAL_DEVICE_FLOAT_CONTROLS_PROPERTIES,
                pNext: null_mut(),
                denormBehaviorIndependence: 0,
                roundingModeIndependence: 0,
                bits: [0; 15],
            };
            let mut drv = DriverProperties {
                sType: ST_PHYSICAL_DEVICE_DRIVER_PROPERTIES,
                pNext: &mut fc as *mut _ as *mut c_void,
                driverID: 0,
                driverName: [0; 256],
                driverInfo: [0; 256],
                conformanceVersion: [0; 4],
            };
            let mut p2 = PhysicalDeviceProperties2 {
                sType: ST_PHYSICAL_DEVICE_PROPERTIES_2,
                pNext: &mut drv as *mut _ as *mut c_void,
                props: [0; 128],
            };
            (f.vkGetPhysicalDeviceProperties2)(phys, &mut p2);
            let pb: &[u8] = std::slice::from_raw_parts(p2.props.as_ptr() as *const u8, 1024);
            let word = |o: usize| u32::from_le_bytes([pb[o], pb[o + 1], pb[o + 2], pb[o + 3]]);
            let api = word(0);
            let name_bytes = &pb[20..276];
            let name = String::from_utf8_lossy(
                &name_bytes[..name_bytes.iter().position(|&c| c == 0).unwrap_or(256)],
            )
            .into_owned();
            let mut af = AtomicFloatFeatures {
                sType: ST_PHYSICAL_DEVICE_SHADER_ATOMIC_FLOAT_FEATURES_EXT,
                pNext: null_mut(),
                bits: [0; 12],
            };
            let mut f2 = PhysicalDeviceFeatures2 {
                sType: ST_PHYSICAL_DEVICE_FEATURES_2,
                pNext: &mut af as *mut _ as *mut c_void,
                features: [0; 55],
            };
            (f.vkGetPhysicalDeviceFeatures2)(phys, &mut f2);
            let info = DeviceInfo {
                name,
                api_version: format!("{}.{}.{}", api >> 22, (api >> 12) & 0x3FF, api & 0xFFF),
                driver_version_raw: word(4),
                driver_name: cstr(&drv.driverName),
                driver_info: cstr(&drv.driverInfo),
                signed_zero_inf_nan_preserve_f32: fc.bits[1] != 0,
                denorm_preserve_f32: fc.bits[4] != 0,
                rounding_mode_rte_f32: fc.bits[10] != 0,
                buffer_float32_atomic_add: af.bits[1] != 0,
            };

            let mut qn = 0u32;
            (f.vkGetPhysicalDeviceQueueFamilyProperties)(phys, &mut qn, null_mut());
            let mut qs = vec![QueueFamilyProperties::default(); qn as usize];
            (f.vkGetPhysicalDeviceQueueFamilyProperties)(phys, &mut qn, qs.as_mut_ptr());
            let family = qs
                .iter()
                .position(|q| q.queueFlags & QUEUE_COMPUTE != 0)
                .ok_or("no compute queue")? as u32;
            let prio = 1.0f32;
            let qci = DeviceQueueCreateInfo {
                sType: ST_DEVICE_QUEUE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                queueFamilyIndex: family,
                queueCount: 1,
                pQueuePriorities: &prio,
            };
            let dci = DeviceCreateInfo {
                sType: ST_DEVICE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                queueCreateInfoCount: 1,
                pQueueCreateInfos: &qci,
                enabledLayerCount: 0,
                ppEnabledLayerNames: null(),
                enabledExtensionCount: 0,
                ppEnabledExtensionNames: null(),
                pEnabledFeatures: null(),
            };
            let mut device = null_mut();
            ok(
                (f.vkCreateDevice)(phys, &dci, null(), &mut device),
                "vkCreateDevice",
            )?;
            let mut queue = null_mut();
            (f.vkGetDeviceQueue)(device, family, 0, &mut queue);
            let mut mem_props: MemoryProperties = std::mem::zeroed();
            (f.vkGetPhysicalDeviceMemoryProperties)(phys, &mut mem_props);
            Ok(Vk {
                f,
                instance,
                phys,
                device,
                queue,
                family,
                mem_props,
                info,
            })
        }
    }

    /// Runs entry point `entry` of the module `spv` over `groups` workgroups, with `args` in
    /// the kernel's parameter order (ADR-0027's interim ABI: buffers bind in order at set 0,
    /// scalars are push constants at 4-byte steps). Gives every buffer's contents afterwards.
    pub fn run(
        &self,
        spv: &[u32],
        entry: &str,
        args: &[Arg],
        groups: [u32; 2],
    ) -> Result<Vec<Vec<u32>>, String> {
        let f = &self.f;
        let d = self.device;
        unsafe {
            let mut bufs: Vec<(NdHandle, NdHandle, usize)> = Vec::new();
            let mut scalars: Vec<u32> = Vec::new();
            for a in args {
                match a {
                    Arg::Scalar(v) => scalars.push(*v),
                    Arg::Buf(words) => {
                        let n = words.len().max(1);
                        let bci = BufferCreateInfo {
                            sType: ST_BUFFER_CREATE_INFO,
                            pNext: null(),
                            flags: 0,
                            size: (n * 4) as u64,
                            usage: BUFFER_USAGE_STORAGE,
                            sharingMode: 0,
                            queueFamilyIndexCount: 0,
                            pQueueFamilyIndices: null(),
                        };
                        let mut b = 0;
                        ok(
                            (f.vkCreateBuffer)(d, &bci, null(), &mut b),
                            "vkCreateBuffer",
                        )?;
                        let mut req = MemoryRequirements::default();
                        (f.vkGetBufferMemoryRequirements)(d, b, &mut req);
                        let want = MEM_HOST_VISIBLE | MEM_HOST_COHERENT;
                        let ty = (0..self.mem_props.memoryTypeCount)
                            .find(|&i| {
                                req.memoryTypeBits & (1 << i) != 0
                                    && self.mem_props.memoryTypes[i as usize][0] & want == want
                            })
                            .ok_or("no host-visible coherent memory")?;
                        let mai = MemoryAllocateInfo {
                            sType: ST_MEMORY_ALLOCATE_INFO,
                            pNext: null(),
                            allocationSize: req.size,
                            memoryTypeIndex: ty,
                        };
                        let mut mem = 0;
                        ok(
                            (f.vkAllocateMemory)(d, &mai, null(), &mut mem),
                            "vkAllocateMemory",
                        )?;
                        ok((f.vkBindBufferMemory)(d, b, mem, 0), "vkBindBufferMemory")?;
                        let mut p = null_mut();
                        ok(
                            (f.vkMapMemory)(d, mem, 0, u64::MAX, 0, &mut p),
                            "vkMapMemory",
                        )?;
                        std::ptr::copy_nonoverlapping(words.as_ptr(), p as *mut u32, words.len());
                        (f.vkUnmapMemory)(d, mem);
                        bufs.push((b, mem, words.len()));
                    }
                }
            }
            let smci = ShaderModuleCreateInfo {
                sType: ST_SHADER_MODULE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                codeSize: spv.len() * 4,
                pCode: spv.as_ptr(),
            };
            let mut module = 0;
            ok(
                (f.vkCreateShaderModule)(d, &smci, null(), &mut module),
                "vkCreateShaderModule",
            )?;
            let bindings: Vec<DescriptorSetLayoutBinding> = (0..bufs.len())
                .map(|i| DescriptorSetLayoutBinding {
                    binding: i as u32,
                    descriptorType: DESCRIPTOR_STORAGE_BUFFER,
                    descriptorCount: 1,
                    stageFlags: STAGE_COMPUTE,
                    pImmutableSamplers: null(),
                })
                .collect();
            let dslci = DescriptorSetLayoutCreateInfo {
                sType: ST_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
                pNext: null(),
                flags: 0,
                bindingCount: bindings.len() as u32,
                pBindings: bindings.as_ptr(),
            };
            let mut dsl = 0;
            ok(
                (f.vkCreateDescriptorSetLayout)(d, &dslci, null(), &mut dsl),
                "set layout",
            )?;
            let pcr = PushConstantRange {
                stageFlags: STAGE_COMPUTE,
                offset: 0,
                size: (scalars.len() * 4) as u32,
            };
            let plci = PipelineLayoutCreateInfo {
                sType: ST_PIPELINE_LAYOUT_CREATE_INFO,
                pNext: null(),
                flags: 0,
                setLayoutCount: 1,
                pSetLayouts: &dsl,
                pushConstantRangeCount: (!scalars.is_empty()) as u32,
                pPushConstantRanges: &pcr,
            };
            let mut layout = 0;
            ok(
                (f.vkCreatePipelineLayout)(d, &plci, null(), &mut layout),
                "pipeline layout",
            )?;
            let ename = CString::new(entry).unwrap();
            let cpci = ComputePipelineCreateInfo {
                sType: ST_COMPUTE_PIPELINE_CREATE_INFO,
                pNext: null(),
                flags: 0,
                stage: PipelineShaderStageCreateInfo {
                    sType: ST_PIPELINE_SHADER_STAGE_CREATE_INFO,
                    pNext: null(),
                    flags: 0,
                    stage: STAGE_COMPUTE,
                    module,
                    pName: ename.as_ptr(),
                    pSpecializationInfo: null(),
                },
                layout,
                basePipelineHandle: 0,
                basePipelineIndex: -1,
            };
            let mut pipeline = 0;
            ok(
                (f.vkCreateComputePipelines)(d, 0, 1, &cpci, null(), &mut pipeline),
                "compute pipeline",
            )?;
            let ps = DescriptorPoolSize {
                ty: DESCRIPTOR_STORAGE_BUFFER,
                descriptorCount: bufs.len().max(1) as u32,
            };
            let dpci = DescriptorPoolCreateInfo {
                sType: ST_DESCRIPTOR_POOL_CREATE_INFO,
                pNext: null(),
                flags: 0,
                maxSets: 1,
                poolSizeCount: 1,
                pPoolSizes: &ps,
            };
            let mut pool = 0;
            ok(
                (f.vkCreateDescriptorPool)(d, &dpci, null(), &mut pool),
                "descriptor pool",
            )?;
            let dsai = DescriptorSetAllocateInfo {
                sType: ST_DESCRIPTOR_SET_ALLOCATE_INFO,
                pNext: null(),
                descriptorPool: pool,
                descriptorSetCount: 1,
                pSetLayouts: &dsl,
            };
            let mut set = 0;
            ok(
                (f.vkAllocateDescriptorSets)(d, &dsai, &mut set),
                "descriptor set",
            )?;
            let infos: Vec<DescriptorBufferInfo> = bufs
                .iter()
                .map(|&(b, _, _)| DescriptorBufferInfo {
                    buffer: b,
                    offset: 0,
                    range: u64::MAX,
                })
                .collect();
            let writes: Vec<WriteDescriptorSet> = infos
                .iter()
                .enumerate()
                .map(|(i, info)| WriteDescriptorSet {
                    sType: ST_WRITE_DESCRIPTOR_SET,
                    pNext: null(),
                    dstSet: set,
                    dstBinding: i as u32,
                    dstArrayElement: 0,
                    descriptorCount: 1,
                    descriptorType: DESCRIPTOR_STORAGE_BUFFER,
                    pImageInfo: null(),
                    pBufferInfo: info,
                    pTexelBufferView: null(),
                })
                .collect();
            (f.vkUpdateDescriptorSets)(d, writes.len() as u32, writes.as_ptr(), 0, null());
            let cpi = CommandPoolCreateInfo {
                sType: ST_COMMAND_POOL_CREATE_INFO,
                pNext: null(),
                flags: 0,
                queueFamilyIndex: self.family,
            };
            let mut cpool = 0;
            ok(
                (f.vkCreateCommandPool)(d, &cpi, null(), &mut cpool),
                "command pool",
            )?;
            let cbai = CommandBufferAllocateInfo {
                sType: ST_COMMAND_BUFFER_ALLOCATE_INFO,
                pNext: null(),
                commandPool: cpool,
                level: 0,
                commandBufferCount: 1,
            };
            let mut cb = null_mut();
            ok(
                (f.vkAllocateCommandBuffers)(d, &cbai, &mut cb),
                "command buffer",
            )?;
            let cbbi = CommandBufferBeginInfo {
                sType: ST_COMMAND_BUFFER_BEGIN_INFO,
                pNext: null(),
                flags: 1,
                pInheritanceInfo: null(),
            };
            ok((f.vkBeginCommandBuffer)(cb, &cbbi), "begin")?;
            (f.vkCmdBindPipeline)(cb, BIND_POINT_COMPUTE, pipeline);
            (f.vkCmdBindDescriptorSets)(cb, BIND_POINT_COMPUTE, layout, 0, 1, &set, 0, null());
            if !scalars.is_empty() {
                (f.vkCmdPushConstants)(
                    cb,
                    layout,
                    STAGE_COMPUTE,
                    0,
                    (scalars.len() * 4) as u32,
                    scalars.as_ptr() as *const c_void,
                );
            }
            (f.vkCmdDispatch)(cb, groups[0], groups[1], 1);
            let mb = MemoryBarrier {
                sType: ST_MEMORY_BARRIER,
                pNext: null(),
                srcAccessMask: ACCESS_SHADER_WRITE,
                dstAccessMask: ACCESS_HOST_READ,
            };
            (f.vkCmdPipelineBarrier)(
                cb,
                PIPE_STAGE_COMPUTE_SHADER,
                PIPE_STAGE_HOST,
                0,
                1,
                &mb,
                0,
                null(),
                0,
                null(),
            );
            ok((f.vkEndCommandBuffer)(cb), "end")?;
            let fci = FenceCreateInfo {
                sType: ST_FENCE_CREATE_INFO,
                pNext: null(),
                flags: 0,
            };
            let mut fence = 0;
            ok((f.vkCreateFence)(d, &fci, null(), &mut fence), "fence")?;
            let si = SubmitInfo {
                sType: ST_SUBMIT_INFO,
                pNext: null(),
                waitSemaphoreCount: 0,
                pWaitSemaphores: null(),
                pWaitDstStageMask: null(),
                commandBufferCount: 1,
                pCommandBuffers: &cb,
                signalSemaphoreCount: 0,
                pSignalSemaphores: null(),
            };
            ok((f.vkQueueSubmit)(self.queue, 1, &si, fence), "submit")?;
            ok((f.vkWaitForFences)(d, 1, &fence, 1, 60_000_000_000), "wait")?;
            let mut out = Vec::new();
            for &(b, mem, n) in &bufs {
                let mut p = null_mut();
                ok(
                    (f.vkMapMemory)(d, mem, 0, u64::MAX, 0, &mut p),
                    "vkMapMemory",
                )?;
                out.push(std::slice::from_raw_parts(p as *const u32, n).to_vec());
                (f.vkUnmapMemory)(d, mem);
                (f.vkDestroyBuffer)(d, b, null());
                (f.vkFreeMemory)(d, mem, null());
            }
            (f.vkDestroyFence)(d, fence, null());
            (f.vkDestroyCommandPool)(d, cpool, null());
            (f.vkDestroyDescriptorPool)(d, pool, null());
            (f.vkDestroyPipeline)(d, pipeline, null());
            (f.vkDestroyPipelineLayout)(d, layout, null());
            (f.vkDestroyDescriptorSetLayout)(d, dsl, null());
            (f.vkDestroyShaderModule)(d, module, null());
            Ok(out)
        }
    }
}

impl Drop for Vk {
    fn drop(&mut self) {
        unsafe {
            (self.f.vkDestroyDevice)(self.device, null());
            (self.f.vkDestroyInstance)(self.instance, null());
        }
    }
}
