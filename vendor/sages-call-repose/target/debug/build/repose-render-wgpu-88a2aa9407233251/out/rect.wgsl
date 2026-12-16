struct VSOut {
    @builtin(position)
    pos: vec4<f32>,
    @location(0)
    color0: vec4<f32>,
    @location(1)
    color1: vec4<f32>,
    @location(2)
    xywh: vec4<f32>,
    @location(3)
    radii: vec4<f32>,
    @location(4)
    fwd_mat: vec4<f32>,
    @location(5)
    grad: vec4<f32>,
    @location(6)
    pos_ndc: vec2<f32>,
    @location(7) @interpolate(flat)
    bits: u32
}

@vertex
fn vs_main(@location(0) xywh: vec4<f32>, @location(1) radii: vec4<f32>, @location(2) color0: vec4<f32>, @location(3) color1: vec4<f32>, @location(4) fwd_mat: vec4<f32>, @location(5) grad: vec4<f32>, @location(6) bits: u32, @builtin(vertex_index) v: u32) -> VSOut {
    var positions = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
    let p = positions[v];
    let half = 0.5 * xywh.zw;
    let corner = (p * 2.0 - 1.0) * half;
    let rotated = vec2(fwd_mat.x * corner.x + fwd_mat.y * corner.y, fwd_mat.z * corner.x + fwd_mat.w * corner.y);
    let pos_ndc = xywh.xy + rotated;
    var out: VSOut;
    out.pos = vec4(pos_ndc, 0.0, 1.0);
    out.color0 = color0;
    out.color1 = color1;
    out.xywh = xywh;
    out.radii = radii;
    out.fwd_mat = fwd_mat;
    out.grad = grad;
    out.pos_ndc = pos_ndc;
    out.bits = bits;
    return out;
}

@fragment
fn fs_main(in: VSOut) -> @location(0) vec4<f32> {
    let center_ndc = in.xywh.xy;
    let p_px = (in.pos_ndc - center_ndc) * package_common_G.ndc_to_px;
    let half_px = 0.5 * in.xywh.zw * package_common_G.ndc_to_px;
    let det = max(in.fwd_mat.x * in.fwd_mat.w - in.fwd_mat.y * in.fwd_mat.z, 1e-6);
    let unrotated_px = vec2((in.fwd_mat.w * p_px.x - in.fwd_mat.y * p_px.y) / det, (-in.fwd_mat.z * p_px.x + in.fwd_mat.x * p_px.y) / det);
    let d = package_common__3sdf_round_box_px(unrotated_px, half_px, in.radii);
    let w = max(fwidth(d), 0.0001);
    let alpha_cov = 1.0 - smoothstep(-w, w, d);
    let scale_px = vec2(length(vec2(in.fwd_mat.x, in.fwd_mat.z)), length(vec2(in.fwd_mat.y, in.fwd_mat.w)));
    let local_px = vec2(unrotated_px.x * scale_px.x, -unrotated_px.y * scale_px.y) + half_px;
    let base = package_common__2eval_brush_px(in.color0, in.color1, in.grad, in.bits, local_px);
    let a = base.a * alpha_cov;
    return vec4(base.rgb * a, a);
}

struct package_common_Globals {
    ndc_to_px: vec2<f32>,
    _pad: vec2<f32>
}

@group(0) @binding(0)
var<uniform> package_common_G: package_common_Globals;

@group(1) @binding(0)
var package_common__1SHAPE_STOPS: texture_2d<f32>;

fn package_common__2stop_color_at(table: u32, i: u32) -> vec4<f32> {
    return textureLoad(package_common__1SHAPE_STOPS, vec2<i32>(i32(i), i32(table)), 0);
}

fn package_common__2stop_offset_at(table: u32, i: u32) -> f32 {
    return textureLoad(package_common__1SHAPE_STOPS, vec2<i32>(8i + i32(i), i32(table)), 0).r;
}

fn package_common__1stop_count(table: u32) -> u32 {
    return u32(textureLoad(package_common__1SHAPE_STOPS, vec2<i32>(16, i32(table)), 0).r + 0.5);
}

fn package_common__2brush_type_of(bits: u32) -> u32 {
    return bits & 3u;
}

fn package_common__2grad_kind_of(bits: u32) -> u32 {
    return (bits >> 2u) & 3u;
}

fn package_common__2tile_mode_of(bits: u32) -> u32 {
    return (bits >> 4u) & 3u;
}

fn package_common__1apply_tile(t: f32, tile_mode: u32) -> f32 {
    if tile_mode == 1u {
        return t - floor(t);
    }
    if tile_mode == 2u {
        let m = t - floor(t * 0.5) * 2.0;
        return select(m, 2.0 - m, m > 1.0);
    }
    return clamp(t, 0.0, 1.0);
}

fn package_common__2stop_table_of(bits: u32) -> u32 {
    return (bits >> 8u) & 4095u;
}

fn package_common__2eval_shape_stops(t: f32, table: u32) -> vec4<f32> {
    let count = package_common__1stop_count(table);
    if count == 0u {
        return vec4<f32>(0.0);
    }
    if count == 1u || t <= package_common__2stop_offset_at(table, 0u) {
        return package_common__2stop_color_at(table, 0u);
    }
    let last = count - 1u;
    if t >= package_common__2stop_offset_at(table, last) {
        return package_common__2stop_color_at(table, last);
    }
    for (var i = 0u; i < last; i = i + 1u) {
        if t < package_common__2stop_offset_at(table, i + 1u) {
            let lo = package_common__2stop_offset_at(table, i);
            let span = max(package_common__2stop_offset_at(table, i + 1u) - lo, 1e-6);
            let f = clamp((t - lo) / span, 0.0, 1.0);
            return mix(package_common__2stop_color_at(table, i), package_common__2stop_color_at(table, i + 1u), f);
        }
    }
    return package_common__2stop_color_at(table, last);
}

fn package_common__2eval_brush_px(color0: vec4<f32>, color1: vec4<f32>, grad: vec4<f32>, bits: u32, local_px: vec2<f32>) -> vec4<f32> {
    if package_common__2brush_type_of(bits) == 0u {
        return color0;
    }
    let tile_mode = package_common__2tile_mode_of(bits);
    let grad_p0 = grad.xy;
    let grad_p1 = grad.zw;
    let kind = package_common__2grad_kind_of(bits);
    var t: f32;
    if kind == 1u {
        let d = distance(local_px, grad_p0);
        let radius = max(grad_p1.x, 0.001);
        t = d / radius;
    }
    else if kind == 2u {
        let rel = local_px - grad_p0;
        var frac = atan2(rel.y, rel.x) / 6.2831853;
        if frac < 0.0 {
            frac += 1.0;
        }
        t = frac;
    }
    else {
        let dir = grad_p1 - grad_p0;
        let len2 = max(dot(dir, dir), 1e-6);
        t = dot(local_px - grad_p0, dir) / len2;
    }
    t = package_common__1apply_tile(t, tile_mode);
    if package_common__2brush_type_of(bits) == 2u {
        return package_common__2eval_shape_stops(t, package_common__2stop_table_of(bits));
    }
    return mix(color0, color1, t);
}

fn package_common__1corner_radius(p: vec2<f32>, r: vec4<f32>) -> f32 {
    return select(select(r[3], r[2], p.x >= 0.0), select(r[0], r[1], p.x >= 0.0), p.y >= 0.0);
}

fn package_common__3sdf_round_box_px(p_px: vec2<f32>, half_px: vec2<f32>, r: vec4<f32>) -> f32 {
    let ri = package_common__1corner_radius(p_px, r);
    let ri_clamped = max(ri, 0.0);
    let q = abs(p_px) - (half_px - vec2<f32>(ri_clamped, ri_clamped));
    let outside = max(q, vec2<f32>(0.0));
    let inside = min(max(q.x, q.y), 0.0);
    return length(outside) + inside - ri_clamped;
}
