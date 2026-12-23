// SPDX-License-Identifier: GPL-3.0-only

use std::{
    ffi::{c_char, c_void},
    ptr::{NonNull, null, null_mut},
};

type Handle = *mut c_void;
type Release = unsafe extern "system" fn(Handle) -> i32;
type ContextNotify = unsafe extern "system" fn(*const c_char, *const c_void, usize, Handle);
type ProgramNotify = unsafe extern "system" fn(Handle, Handle);
type Proc = unsafe extern "system" fn() -> isize;

const CL_SUCCESS: i32 = 0;
const CL_TRUE: u32 = 1;
const CL_DEVICE_TYPE_GPU: u64 = 1 << 2;
const CL_MEM_WRITE_ONLY: u64 = 1 << 1;
const CL_MEM_READ_ONLY: u64 = 1 << 2;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0800;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, len: u32) -> u32;
    fn LoadLibraryExW(path: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(module: Handle, name: *const c_char) -> Option<Proc>;
    fn FreeLibrary(module: Handle) -> i32;
}

struct Library(NonNull<c_void>);

impl Library {
    fn open() -> Option<Self> {
        const SUFFIX: &[u8] = b"\\OpenCL.dll\0";
        let mut path = [0u16; 260];
        // SAFETY: path has room for the number of UTF-16 code units passed to Win32.
        unsafe {
            let len = GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) as usize;
            if len == 0 || len > path.len() - SUFFIX.len() {
                return None;
            }
            for (unit, &byte) in path[len..].iter_mut().zip(SUFFIX) {
                *unit = u16::from(byte);
            }
            NonNull::new(LoadLibraryExW(
                path.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            ))
            .map(Self)
        }
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: this instance owns a reference from LoadLibraryExW.
        unsafe { FreeLibrary(self.0.as_ptr()) };
    }
}

// Each symbol is paired with its OpenCL C API signature and the Windows calling convention.
macro_rules! opencl_api {
    ($($name:ident = $symbol:ident: $signature:ty;)*) => {
        struct Api {
            $($name: $signature,)*
        }

        impl Api {
            fn load(library: &Library) -> Option<Self> {
                // SAFETY: each name is NUL-terminated. The given ABI and type match that
                // export of the system OpenCL loader, which outlives all API calls.
                unsafe {
                    Some(Self {
                        $($name: std::mem::transmute::<Proc, $signature>(GetProcAddress(
                            library.0.as_ptr(),
                            concat!(stringify!($symbol), "\0").as_ptr().cast(),
                        )?),)*
                    })
                }
            }
        }
    };
}

opencl_api! {
    platforms = clGetPlatformIDs: unsafe extern "system" fn(u32, *mut Handle, *mut u32) -> i32;
    devices = clGetDeviceIDs: unsafe extern "system" fn(Handle, u64, u32, *mut Handle, *mut u32) -> i32;
    context = clCreateContext: unsafe extern "system" fn(*const isize, u32, *const Handle, Option<ContextNotify>, Handle, *mut i32) -> Handle;
    queue = clCreateCommandQueue: unsafe extern "system" fn(Handle, Handle, u64, *mut i32) -> Handle;
    program = clCreateProgramWithSource: unsafe extern "system" fn(Handle, u32, *const *const c_char, *const usize, *mut i32) -> Handle;
    build = clBuildProgram: unsafe extern "system" fn(Handle, u32, *const Handle, *const c_char, Option<ProgramNotify>, Handle) -> i32;
    kernel = clCreateKernel: unsafe extern "system" fn(Handle, *const c_char, *mut i32) -> Handle;
    buffer = clCreateBuffer: unsafe extern "system" fn(Handle, u64, usize, Handle, *mut i32) -> Handle;
    set_arg = clSetKernelArg: unsafe extern "system" fn(Handle, u32, usize, *const c_void) -> i32;
    write = clEnqueueWriteBuffer: unsafe extern "system" fn(Handle, Handle, u32, usize, usize, *const c_void, u32, *const Handle, *mut Handle) -> i32;
    read = clEnqueueReadBuffer: unsafe extern "system" fn(Handle, Handle, u32, usize, usize, *mut c_void, u32, *const Handle, *mut Handle) -> i32;
    enqueue = clEnqueueNDRangeKernel: unsafe extern "system" fn(Handle, Handle, u32, *const usize, *const usize, *const usize, u32, *const Handle, *mut Handle) -> i32;
    finish = clFinish: unsafe extern "system" fn(Handle) -> i32;
    release_context = clReleaseContext: Release;
    release_queue = clReleaseCommandQueue: Release;
    release_program = clReleaseProgram: Release;
    release_kernel = clReleaseKernel: Release;
    release_buffer = clReleaseMemObject: Release;
}

struct Object(NonNull<c_void>, Release);

impl Object {
    fn new(handle: Handle, status: i32, release: Release) -> Option<Self> {
        if status != CL_SUCCESS {
            return None;
        }
        NonNull::new(handle).map(|handle| Self(handle, release))
    }

    fn handle(&self) -> Handle {
        self.0.as_ptr()
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: the source DLL is still loaded and each object has its matching release.
        unsafe { (self.1)(self.handle()) };
    }
}

#[derive(Default)]
struct Buffer {
    storage: Option<(usize, Object)>,
}

impl Buffer {
    fn reserve(&mut self, api: &Api, context: Handle, flags: u64, bytes: usize) -> Option<Handle> {
        if let Some((capacity, object)) = &self.storage
            && *capacity >= bytes
        {
            return Some(object.handle());
        }
        let mut status = 0;
        // SAFETY: context is live, bytes is nonzero, and no host pointer is supplied.
        let handle = unsafe { (api.buffer)(context, flags, bytes, null_mut(), &mut status) };
        let object = Object::new(handle, status, api.release_buffer)?;
        self.storage = Some((bytes, object));
        Some(handle)
    }
}

/// 持有一个可重复提交的 GPU 投影内核和队列，独立于渲染设备。
pub(super) struct Kernel {
    input: Buffer,
    output: Buffer,
    kernel: Object,
    queue: Object,
    context: Object,
    api: Api,
    // 字段按声明顺序释放：释放所有 OpenCL 对象后再卸载 DLL。
    _library: Library,
}

// SAFETY: OpenCL objects can be used or released from other host threads. Kernel
// arguments and queue submissions are only accessed through an exclusive borrow.
unsafe impl Send for Kernel {}

impl Kernel {
    /// 从项目内置的 OpenCL C `source` 编译 `project`；初始化失败时返回 `None`。
    pub(super) fn new(source: &'static str) -> Option<Self> {
        if source.is_empty() {
            return None;
        }
        let library = Library::open()?;
        let api = Api::load(&library)?;
        let mut count = 0;
        // SAFETY: count is writable and the second call receives exactly count
        // slots. Each returned GPU belongs to the platform used to select it.
        unsafe {
            if (api.platforms)(0, null_mut(), &mut count) != CL_SUCCESS || count == 0 {
                return None;
            }
            let mut platforms = vec![null_mut(); count as usize];
            if (api.platforms)(count, platforms.as_mut_ptr(), null_mut()) != CL_SUCCESS {
                return None;
            }
            for platform in platforms {
                let mut device = null_mut();
                if (api.devices)(platform, CL_DEVICE_TYPE_GPU, 1, &mut device, null_mut())
                    != CL_SUCCESS
                {
                    continue;
                }
                if let Some((context, queue, kernel)) = api.compile(device, source) {
                    return Some(Self {
                        input: Buffer::default(),
                        output: Buffer::default(),
                        kernel,
                        queue,
                        context,
                        api,
                        _library: library,
                    });
                }
            }
        }
        None
    }

    /// 上传非空的 `input`，按 `output` 的元素数运行并读回结果。
    ///
    /// 内核按调用方提供的输入布局索引数据。返回 `false` 时丢弃输出。
    pub(super) fn run(&mut self, input: &[u32], output: &mut [u32]) -> bool {
        if input.is_empty() || output.is_empty() {
            return false;
        }
        let input_bytes = size_of_val(input);
        let output_bytes = size_of_val(output);
        let context = self.context.handle();
        let Some(source) = self
            .input
            .reserve(&self.api, context, CL_MEM_READ_ONLY, input_bytes)
        else {
            return false;
        };
        let Some(destination) =
            self.output
                .reserve(&self.api, context, CL_MEM_WRITE_ONLY, output_bytes)
        else {
            return false;
        };
        let kernel = self.kernel.handle();
        let queue = self.queue.handle();
        let size = output.len();
        let api = &self.api;
        // SAFETY: all handles are live and both buffers cover their slice byte lengths.
        // Transfers are blocking, so the driver does not keep either slice pointer.
        unsafe {
            for (index, buffer) in [source, destination].into_iter().enumerate() {
                if (api.set_arg)(
                    kernel,
                    index as u32,
                    size_of::<Handle>(),
                    (&raw const buffer).cast(),
                ) != CL_SUCCESS
                {
                    return false;
                }
            }
            if (api.write)(
                queue,
                source,
                CL_TRUE,
                0,
                input_bytes,
                input.as_ptr().cast(),
                0,
                null(),
                null_mut(),
            ) != CL_SUCCESS
                || (api.enqueue)(
                    queue,
                    kernel,
                    1,
                    null(),
                    &size,
                    null(),
                    0,
                    null(),
                    null_mut(),
                ) != CL_SUCCESS
            {
                return false;
            }
            if (api.read)(
                queue,
                destination,
                CL_TRUE,
                0,
                output_bytes,
                output.as_mut_ptr().cast(),
                0,
                null(),
                null_mut(),
            ) == CL_SUCCESS
            {
                return true;
            }
            // A failed read may not have waited for the enqueued kernel.
            (api.finish)(queue);
            false
        }
    }
}

impl Api {
    fn compile(&self, device: Handle, source: &str) -> Option<(Object, Object, Object)> {
        let mut status = 0;
        // SAFETY: device comes from this API; source is nonempty and its exact byte
        // length is passed. OpenCL copies source and builds synchronously without callbacks.
        unsafe {
            let context = (self.context)(null(), 1, &device, None, null_mut(), &mut status);
            let context = Object::new(context, status, self.release_context)?;
            let program = (self.program)(
                context.handle(),
                1,
                &source.as_ptr().cast(),
                &source.len(),
                &mut status,
            );
            let program = Object::new(program, status, self.release_program)?;
            if (self.build)(
                program.handle(),
                1,
                &device,
                c"-cl-std=CL1.2".as_ptr(),
                None,
                null_mut(),
            ) != CL_SUCCESS
            {
                return None;
            }
            let kernel = (self.kernel)(program.handle(), c"project".as_ptr(), &mut status);
            let kernel = Object::new(kernel, status, self.release_kernel)?;
            let queue = (self.queue)(context.handle(), device, 0, &mut status);
            let queue = Object::new(queue, status, self.release_queue)?;
            Some((context, queue, kernel))
        }
    }
}
