// For shaders that go through the particles of many emitters at once.

struct Order {
    first_job: u32,
    job_count: u32,
    threads: u32,
}
var<immediate> order: Order;

@group(1) @binding(1) var<storage, read> emitters: array<Emitter>;
@group(1) @binding(2) var<storage, read> samples: array<Sample>;
@group(1) @binding(3) var<storage, read> jobs: array<Job>;

fn find_job(thread: u32) -> u32 {
    var low = order.first_job;
    var high = low + order.job_count;
    while high - low > 1u {
        let middle = (low + high) / 2u;
        if jobs[middle].first_thread <= thread {
            low = middle;
        } else {
            high = middle;
        }
    }
    return low;
}
