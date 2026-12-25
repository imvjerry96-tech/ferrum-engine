//! Cuts triangles into clusters at every level of detail, with the help of
//! meshoptimizer's cluster builder.

use std::{
    ffi::{c_int, c_void},
    slice,
};

use meshopt::{ClodGroup, clod_default_config, ffi};

pub(crate) struct Input<'a> {
    pub indices: &'a [u32],
    /// Changes when `widen` is set.
    pub positions: &'a mut [[f32; 3]],
    /// Rows of numbers that should stay the same, besides the place.
    pub attributes: &'a [f32],
    /// How much each of a row's numbers counts, in centimetres.
    pub weights: &'a [f32],
    /// One bit for every number in a row that may differ on both sides of a seam.
    pub seams: u32,
    /// Points that must not move, or nothing.
    pub fixed: &'a [u8],
    /// Leaves and grass are thinned out rather than smoothed. What is left
    /// grows, so that together it covers as much as before.
    pub widen: bool,
}

/// A cluster and the group it was simplified from, or -1.
pub(crate) struct Found<'a> {
    pub refined: i32,
    pub indices: &'a [u32],
}

/// The same, once it has been copied: the number of its own group, that of the
/// one it was simplified from, and its triangles.
pub(crate) struct Piece {
    pub group: usize,
    pub refined: i32,
    pub indices: Vec<u32>,
}

/// Calls `output` for one group of clusters after another, together with the
/// places of all points at that time. It returns the number of the group.
pub(crate) fn build<F>(max_triangles: usize, input: Input, output: F)
where
    F: FnMut(ClodGroup, &[Found], &[[f32; 3]]) -> i32,
{
    let count = input.positions.len();
    let row = input.weights.len();
    assert_eq!(input.attributes.len(), count * row, "a row of numbers for every point");
    assert!(input.fixed.is_empty() || input.fixed.len() == count, "all points or none");
    assert!(input.indices.iter().all(|i| (*i as usize) < count), "triangles are about these points");
    assert!(row <= 32, "no more than 32 numbers in a row");
    let positions = input.positions.as_mut_ptr();
    let mesh = ffi::clodMesh {
        indices: input.indices.as_ptr(),
        index_count: input.indices.len(),
        vertex_count: count,
        vertex_positions: positions.cast(),
        vertex_positions_stride: size_of::<[f32; 3]>(),
        vertex_attributes: input.attributes.as_ptr(),
        vertex_attributes_stride: size_of_val(input.weights),
        vertex_lock: if input.fixed.is_empty() { std::ptr::null() } else { input.fixed.as_ptr() },
        attribute_weights: input.weights.as_ptr(),
        attribute_count: row,
        attribute_protect_mask: input.seams,
    };
    let mut config = clod_default_config(max_triangles);
    config.simplify_dilate_borders = input.widen;
    let mut call = Call { output, positions, count };
    // SAFETY: all pointers come from slices that live until the end of this
    // function and were checked above. Points are only written by the builder,
    // through a pointer made from an exclusive reference, and never while
    // `receive` looks at them.
    unsafe { ffi::clodBuild(config, mesh, (&raw mut call).cast(), Some(receive::<F>)) };
}

struct Call<F> {
    output: F,
    positions: *const [f32; 3],
    count: usize,
}

unsafe extern "C" fn receive<F>(
    context: *mut c_void,
    group: ClodGroup,
    clusters: *const ffi::clodCluster,
    cluster_count: usize,
) -> c_int
where
    F: FnMut(ClodGroup, &[Found], &[[f32; 3]]) -> i32,
{
    // SAFETY: `build` passes a `Call<F>` along, and the builder describes its
    // clusters with valid pointers that stay until this function returns.
    let (call, clusters, positions) = unsafe {
        let call = &mut *context.cast::<Call<F>>();
        let positions = slice::from_raw_parts(call.positions, call.count);
        (call, slice::from_raw_parts(clusters, cluster_count), positions)
    };
    let found: Vec<Found> = clusters
        .iter()
        .map(|cluster| Found {
            refined: cluster.refined,
            // SAFETY: as above.
            indices: unsafe { slice::from_raw_parts(cluster.indices, cluster.index_count) },
        })
        .collect();
    (call.output)(group, &found, positions)
}
