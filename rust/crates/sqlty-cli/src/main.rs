//! A standalone `sqlty` executable over [`sqlty_cli::native`].

/// `sqlty check` on all cores runs about 1.25 times faster than on glibc malloc and about
/// five times faster than on musl's.
#[cfg(target_os = "linux")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Commits arena memory as pages are touched, as `sqlty-ext` does. mimalloc commits whole
/// arenas up front on Linux, which raised peak memory by about 45 MB; touching pages costs
/// 4 to 5 % more CPU on large projects. `MIMALLOC_ARENA_EAGER_COMMIT` still overrides it.
#[cfg(target_os = "linux")]
#[used]
#[link_section = ".init_array"]
static LAZY_COMMIT: extern "C" fn() = {
    extern "C" fn lazy_commit() {
        /// `mi_option_arena_eager_commit` in mimalloc's `mi_option_t`; the crate has no constant.
        const ARENA_EAGER_COMMIT: libmimalloc_sys::mi_option_t = 4;
        // SAFETY: runs when the executable loads, before any allocation reserves an arena.
        unsafe { libmimalloc_sys::mi_option_set_default(ARENA_EAGER_COMMIT, 0) }
    }
    lazy_commit
};

fn main() {
    std::process::exit(sqlty_cli::native::main());
}
