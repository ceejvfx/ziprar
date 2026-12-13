# Local patch (ZipRAR)

Vendored from crates.io 0.5.8 with one change: the UnRAR C API bindings
and callback use `extern "system"` instead of `extern "C"`.

UnRAR's dll.hpp declares its API with PASCAL (__stdcall on 32-bit
Windows). Rust's `extern "C"` is cdecl on i686-pc-windows-msvc, which
produces undecorated-at-link-time mismatches (_RAROpenArchiveEx vs
_RAROpenArchiveEx@4) and would corrupt the stack if forced. On x86_64
and on Unix, "system" is identical to "C", so behavior there is
unchanged. This patch is what makes the 32-bit Windows build link.
