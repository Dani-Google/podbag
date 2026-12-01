"""Run a CUDA kernel with the NVIDIA driver API, without a CPU fallback."""
import ctypes as c
import os
import sys


PTX = b"""
.version 7.0
.target sm_70
.address_size 64
.visible .entry add_pair(
    .param .u64 output, .param .f32 left, .param .f32 right
) {
    .reg .b64 %address;
    .reg .f32 %first, %second, %sum;
    ld.param.u64 %address, [output];
    ld.param.f32 %first, [left];
    ld.param.f32 %second, [right];
    add.f32 %sum, %first, %second;
    st.global.f32 [%address], %sum;
    ret;
}
"""


def run():
    cuda = c.CDLL("libcuda.so.1")

    def invoke(name, *args):
        error = getattr(cuda, name)(*args)
        if error:
            label = c.c_char_p()
            cuda.cuGetErrorName(error, c.byref(label))
            raise SystemExit(f"{name} failed: {error} {label.value}")

    invoke("cuInit", 0)
    version = c.c_int()
    count = c.c_int()
    device = c.c_int()
    name = c.create_string_buffer(256)
    invoke("cuDriverGetVersion", c.byref(version))
    invoke("cuDeviceGetCount", c.byref(count))
    assert count.value >= 1, count.value
    if len(sys.argv) > 1:
        assert count.value == int(sys.argv[1]), count.value
    invoke("cuDeviceGet", c.byref(device), 0)
    invoke("cuDeviceGetName", name, len(name), device)
    print(f"CUDA_DEVICE={name.value.decode()}")
    print(f"CUDA_DEVICE_COUNT={count.value} CUDA_DRIVER_API={version.value}")
    if os.path.exists("/proc/self/mountinfo"):
        with open("/proc/self/mountinfo") as mounts:
            for line in mounts:
                words = line.split()
                if len(words) >= 6 and "libcuda.so" in words[4]:
                    print(f"DRIVER_MOUNT={words[4]} OPTIONS={words[5]}")
    context, module, kernel = c.c_void_p(), c.c_void_p(), c.c_void_p()
    output = c.c_uint64()
    invoke("cuCtxCreate_v2", c.byref(context), 0, device)
    try:
        invoke("cuModuleLoadData", c.byref(module), c.c_char_p(PTX))
        invoke("cuModuleGetFunction", c.byref(kernel), module, b"add_pair")
        invoke("cuMemAlloc_v2", c.byref(output), c.c_size_t(4))
        try:
            for left, right in ((7.5, 4.25), (-6.5, 2.25)):
                a, b, result = c.c_float(left), c.c_float(right), c.c_float()
                arguments = (c.c_void_p * 3)(
                    c.cast(c.byref(output), c.c_void_p),
                    c.cast(c.byref(a), c.c_void_p),
                    c.cast(c.byref(b), c.c_void_p),
                )
                invoke("cuLaunchKernel", kernel, 1, 1, 1, 1, 1, 1,
                       0, c.c_void_p(), arguments, c.c_void_p())
                invoke("cuCtxSynchronize")
                invoke("cuMemcpyDtoH_v2", c.byref(result), output, c.c_size_t(4))
                assert result.value == left + right, result.value
                print(f"CUDA_KERNEL {left} + {right} = {result.value}")
        finally:
            invoke("cuMemFree_v2", output)
    finally:
        invoke("cuCtxDestroy_v2", context)
    print("CUDA_COMPUTE_PASS")


if __name__ == "__main__":
    run()
