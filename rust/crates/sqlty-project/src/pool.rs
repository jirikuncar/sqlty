use rayon::prelude::*;

pub(crate) const STACK_RED_ZONE: usize = 2 << 20;
pub(crate) const STACK_SEGMENT: usize = 16 << 20;

/// `work` of every item, in order, on all cores, each on a stack that grows for deeply
/// nested sources.
pub fn par_map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    pool().install(|| {
        items
            .par_iter()
            .map(|item| stacker::maybe_grow(STACK_RED_ZONE, STACK_SEGMENT, || work(item)))
            .collect()
    })
}

#[expect(
    clippy::expect_used,
    reason = "a check cannot go on without its threads"
)]
pub(crate) fn pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .thread_name(|i| format!("sqlty-check-{i}"))
            .stack_size(32 << 20)
            .build()
            .expect("the check threads start")
    })
}
