use crate::model::{AppData, Branch, ItemKind, LeafItem};
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn range(&mut self, min: f32, max: f32) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u64 << 24) as f32);
        min + u * (max - min)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchRef {
    Trunk,
    MainBranch(u64),
    SubBranch(u64),
}

#[derive(Debug, Clone)]
pub struct BranchSegment {
    pub p0: (f32, f32),
    pub c: (f32, f32),
    pub p1: (f32, f32),
    pub w0: f32,
    pub w1: f32,
    pub depth: u8,
    pub t0: f32,
    pub dur: f32,
    pub node_ref: Option<BranchRef>,
    pub label: Option<String>,
    pub label_pos: (f32, f32),
    pub label_always_visible: bool,
    pub is_sprout_inbox: bool,
    pub is_collapsed: bool,
}

#[derive(Debug, Clone)]
pub struct LeafNode {
    pub item_id: u64,
    pub x: f32,
    pub y: f32,
    pub twig_from: (f32, f32),
    pub angle: f32,
    pub radius: f32,
    pub bloom_t: f32,
    pub color_idx: usize,
    pub kind: ItemKind,
    pub missing: bool,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StarSkyTarget {
    MainBranch(u64),
    SubBranch(u64),
    AllBranches,
}

#[derive(Debug, Clone)]
pub struct StarFruitNode {
    pub target: StarSkyTarget,
    pub label: String,
    pub count: usize,
    pub x: f32,
    pub y: f32,
    pub twig_from: (f32, f32),
    pub bloom_t: f32,
}

#[derive(Debug, Clone)]
pub struct BudNode {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub bloom_t: f32,
}

#[derive(Debug, Clone)]
pub struct DropZone {
    pub node_ref: BranchRef,
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub accepts_drop: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TreeLayout {
    pub segments: Vec<BranchSegment>,
    pub leaves: Vec<LeafNode>,
    pub star_fruits: Vec<StarFruitNode>,
    pub buds: Vec<BudNode>,
    pub drop_zones: Vec<DropZone>,
    pub total_dur: f32,
}

pub fn quad_bezier(p0: (f32, f32), c: (f32, f32), p1: (f32, f32), t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    (
        u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p1.0,
        u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p1.1,
    )
}

fn make_curved_segment(
    p0: (f32, f32),
    ang: f32,
    len: f32,
    w0: f32,
    w1: f32,
    depth: u8,
    t0: f32,
    dur: f32,
    rng: &mut SplitMix64,
    node_ref: Option<BranchRef>,
    label: Option<String>,
    label_always_visible: bool,
    is_sprout_inbox: bool,
    is_collapsed: bool,
) -> BranchSegment {
    let p1 = (p0.0 + ang.cos() * len, p0.1 + ang.sin() * len);
    let mx = (p0.0 + p1.0) * 0.5;
    let my = (p0.1 + p1.1) * 0.5;
    let nx = -(p1.1 - p0.1);
    let ny = p1.0 - p0.0;
    let nl = (nx * nx + ny * ny).sqrt().max(1.0);
    let curve = rng.range(-0.22, 0.22) * len;
    let c = (mx + nx / nl * curve, my + ny / nl * curve);
    let label_pos = quad_bezier(p0, c, p1, 0.56);
    BranchSegment {
        p0,
        c,
        p1,
        w0,
        w1,
        depth,
        t0,
        dur,
        node_ref,
        label,
        label_pos,
        label_always_visible,
        is_sprout_inbox,
        is_collapsed,
    }
}

fn clamp_rect(x: f32, y: f32, l: f32, r: f32, t: f32, b: f32) -> (f32, f32) {
    (x.clamp(l, r), y.clamp(t, b))
}

fn transform_layout_points(layout: &mut TreeLayout, mut f: impl FnMut((f32, f32)) -> (f32, f32)) {
    for (i, seg) in layout.segments.iter_mut().enumerate() {
        if i > 0 {
            seg.p0 = f(seg.p0);
        }
        seg.c = f(seg.c);
        seg.p1 = f(seg.p1);
        seg.label_pos = quad_bezier(seg.p0, seg.c, seg.p1, 0.56);
    }
    for leaf in &mut layout.leaves {
        let p = f((leaf.x, leaf.y));
        leaf.x = p.0;
        leaf.y = p.1;
        leaf.twig_from = f(leaf.twig_from);
    }
    for sf in &mut layout.star_fruits {
        let p = f((sf.x, sf.y));
        sf.x = p.0;
        sf.y = p.1;
        sf.twig_from = f(sf.twig_from);
    }
    for bud in &mut layout.buds {
        let p = f((bud.x, bud.y));
        bud.x = p.0;
        bud.y = p.1;
    }
    for dz in &mut layout.drop_zones {
        let p = f((dz.x, dz.y));
        dz.x = p.0;
        dz.y = p.1;
    }
}

fn compute_canopy_bounds(layout: &TreeLayout) -> (f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    let mut include = |x0: f32, x1: f32, y0: f32, y1: f32| {
        min_x = min_x.min(x0);
        max_x = max_x.max(x1);
        min_y = min_y.min(y0);
        max_y = max_y.max(y1);
    };

    for (i, seg) in layout.segments.iter().enumerate() {
        if i > 0 {
            include(seg.p0.0 - 8.0, seg.p0.0 + 8.0, seg.p0.1 - 8.0, seg.p0.1 + 8.0);
        }
        include(seg.c.0 - 8.0, seg.c.0 + 8.0, seg.c.1 - 8.0, seg.c.1 + 8.0);
        include(seg.p1.0 - 8.0, seg.p1.0 + 8.0, seg.p1.1 - 8.0, seg.p1.1 + 8.0);
        if seg.label.is_some() && seg.label_always_visible {
            include(
                seg.label_pos.0 - 42.0,
                seg.label_pos.0 + 42.0,
                seg.label_pos.1 - 14.0,
                seg.label_pos.1 + 14.0,
            );
        }
    }
    for leaf in &layout.leaves {
        let r = leaf.radius + 4.0;
        include(leaf.x - r, leaf.x + r, leaf.y - r, leaf.y + r);
    }
    for sf in &layout.star_fruits {
        include(sf.x - 36.0, sf.x + 36.0, sf.y - 34.0, sf.y + 42.0);
    }
    for bud in &layout.buds {
        include(bud.x - 14.0, bud.x + 14.0, bud.y - 14.0, bud.y + 14.0);
    }

    if !min_x.is_finite() {
        (0.0, 0.0, 0.0, 0.0)
    } else {
        (min_x, max_x, min_y, max_y)
    }
}

fn place_leaf_fan(
    items: &[LeafItem],
    tip: (f32, f32),
    base_ang: f32,
    bloom_base: f32,
    grow_upward: bool,
    safe_l: f32,
    safe_r: f32,
    safe_t: f32,
    safe_b: f32,
    out_leaves: &mut Vec<LeafNode>,
) {
    let count = items.len();
    if count == 0 {
        return;
    }
    let tier_capacity = |row: usize| -> usize {
        match row {
            0 => 5,
            1 => 6,
            2 => 8,
            _ => 10 + (row - 3) * 3,
        }
    };
    let canopy_dir = if grow_upward && tip.1 > safe_t + 120.0 {
        let up = -PI * 0.5;
        let diff = (up - base_ang + PI).rem_euclid(2.0 * PI) - PI;
        base_ang + diff * 0.38
    } else {
        base_ang
    };

    for (idx, item) in items.iter().enumerate() {
        let mut row = 0usize;
        let mut seen = 0usize;
        while idx >= seen + tier_capacity(row) {
            seen += tier_capacity(row);
            row += 1;
        }
        let in_row = idx - seen;
        let row_cnt = tier_capacity(row).min(count - seen);
        let frac = if row_cnt <= 1 {
            0.5
        } else {
            in_row as f32 / (row_cnt - 1) as f32
        };
        let span = (0.48 * (row_cnt.saturating_sub(1)) as f32).clamp(0.0, 1.95);
        let ang = canopy_dir + (frac - 0.5) * span + if row % 2 == 1 { 0.11 } else { 0.0 };
        let dist = 54.0 + row as f32 * 54.0;
        let raw_x = tip.0 + ang.cos() * dist;
        let raw_y = tip.1 + ang.sin() * dist;
        let (x, y) = clamp_rect(raw_x, raw_y, safe_l, safe_r, safe_t, safe_b);
        let mut rng = SplitMix64::new(item.id);
        let color_idx = (rng.next_u64() as usize) % 60;
        out_leaves.push(LeafNode {
            item_id: item.id,
            x,
            y,
            twig_from: tip,
            angle: ang,
            radius: 23.0,
            bloom_t: bloom_base + idx as f32 * 0.016,
            color_idx,
            kind: item.kind,
            missing: item.missing,
            name: item.name.clone(),
            path: item.path.clone(),
        });
    }
}

pub fn build_tree_layout(
    data: &AppData,
    work_w: f32,
    work_h: f32,
    anchor_x: f32,
    anchor_y: f32,
) -> TreeLayout {
    let work_w = work_w.max(320.0);
    let work_h = work_h.max(320.0);
    let anchor = (
        anchor_x.clamp(28.0, work_w - 28.0),
        anchor_y.clamp(28.0, work_h - 24.0),
    );

    let safe_l = 52.0_f32.min(work_w * 0.15);
    let safe_r = (work_w - 52.0_f32.min(work_w * 0.15)).max(safe_l + 80.0);
    let safe_t = 64.0_f32.min(work_h * 0.16);
    let safe_b = (work_h - 44.0_f32.min(work_h * 0.14)).max(safe_t + 80.0);

    let space_l = (anchor.0 - safe_l).max(0.0);
    let space_r = (safe_r - anchor.0).max(0.0);
    let space_t = (anchor.1 - safe_t).max(0.0);
    let space_b = (safe_b - anchor.1).max(0.0);

    let visible_branches: Vec<&Branch> = data.branches.iter().collect();

    let mut layout = TreeLayout::default();

    // Stage 1: Directional awareness & asymmetric bonsai fan
    let grow_upward = space_t >= 200.0 || space_t >= space_b * 0.9;
    let h_bias = ((space_r - space_l) / (space_l + space_r).max(1.0)).clamp(-1.0, 1.0);
    let trunk_angle = if grow_upward {
        -PI * 0.5 + h_bias * 0.36
    } else {
        PI * 0.5 - h_bias * 0.42
    };

    let avail_v = if grow_upward {
        space_t.max(180.0)
    } else {
        space_b.max(180.0)
    };
    let v_scale = (avail_v / 620.0).clamp(0.56, 1.08);
    let trunk_len = (135.0 * v_scale).clamp(68.0, 148.0);

    let mut trunk_rng = SplitMix64::new(0xC0A0_0001);
    let trunk_seg = make_curved_segment(
        anchor,
        trunk_angle,
        trunk_len,
        14.0,
        8.6,
        0,
        0.0,
        0.20,
        &mut trunk_rng,
        Some(BranchRef::Trunk),
        None,
        false,
        false,
        false,
    );
    let trunk_tip = trunk_seg.p1;
    layout.segments.push(trunk_seg);

    let n = visible_branches.len();
    let left_reach = (space_l / 340.0).clamp(0.28, 1.0) * 0.95;
    let right_reach = (space_r / 340.0).clamp(0.28, 1.0) * 0.95;
    let (fan_start, fan_end) = if grow_upward {
        (trunk_angle - left_reach, trunk_angle + right_reach)
    } else {
        // When growing downward (+PI/2), +angle is left and -angle is right
        (trunk_angle - right_reach, trunk_angle + left_reach)
    };
    let main_base_len = (182.0 * v_scale).clamp(88.0, 195.0);
    let threshold = if data.settings.star_threshold == 0 {
        usize::MAX
    } else {
        data.settings.star_threshold.max(1)
    };

    for (bi, branch) in visible_branches.iter().enumerate() {
        let mut br_rng = SplitMix64::new(branch.id);
        let t_frac = if n <= 1 {
            0.5
        } else {
            bi as f32 / (n as f32 - 1.0)
        };
        let ang = if n <= 1 {
            trunk_angle
        } else {
            fan_start + t_frac * (fan_end - fan_start)
        } + br_rng.range(-0.04, 0.04);
        let len = main_base_len * br_rng.range(0.92, 1.08);
        let total = branch.total_items();
        let main_label = if branch.collapsed {
            if total > 0 {
                format!("▸ {} ({})", branch.name, total)
            } else {
                format!("▸ {}", branch.name)
            }
        } else {
            branch.name.clone()
        };
        let seg = make_curved_segment(
            trunk_tip,
            ang,
            len,
            9.4,
            5.0,
            1,
            0.12 + bi as f32 * 0.025,
            0.22,
            &mut br_rng,
            Some(BranchRef::MainBranch(branch.id)),
            Some(main_label),
            data.settings.show_branch_labels || branch.collapsed,
            branch.is_imported_branch(),
            branch.collapsed,
        );
        let tip = seg.p1;
        layout.segments.push(seg);

        layout.drop_zones.push(DropZone {
            node_ref: BranchRef::MainBranch(branch.id),
            label: branch.name.clone(),
            x: tip.0,
            y: tip.1,
            accepts_drop: true,
        });

        if branch.collapsed {
            layout.buds.push(BudNode {
                x: tip.0,
                y: tip.1,
                angle: ang,
                bloom_t: 0.36,
            });
            continue;
        }

        let visible_subs: Vec<_> = branch.sub_branches.iter().collect();

        let sn = visible_subs.len();
        if sn > 0 {
            let sub_span = if sn == 1 {
                0.0
            } else {
                ((sn as f32 - 1.0) * 0.50).clamp(0.40, 1.35)
            };
            let sub_base_len = (116.0 * v_scale).clamp(64.0, 128.0);

            for (si, sb) in visible_subs.iter().enumerate() {
                let mut sb_rng = SplitMix64::new(sb.id);
                let sf = if sn == 1 {
                    0.0
                } else {
                    si as f32 / (sn as f32 - 1.0) - 0.5
                };
                let sang = ang + sf * sub_span + sb_rng.range(-0.04, 0.04);
                let slen = sub_base_len * sb_rng.range(0.92, 1.08);
                let sseg = make_curved_segment(
                    tip,
                    sang,
                    slen,
                    4.0,
                    1.9,
                    2,
                    0.26 + si as f32 * 0.025,
                    0.20,
                    &mut sb_rng,
                    Some(BranchRef::SubBranch(sb.id)),
                    Some(sb.name.clone()),
                    data.settings.show_branch_labels,
                    branch.is_imported_branch(),
                    false,
                );
                let stip = sseg.p1;
                layout.segments.push(sseg);

                layout.drop_zones.push(DropZone {
                    node_ref: BranchRef::SubBranch(sb.id),
                    label: format!("{} / {}", branch.name, sb.name),
                    x: stip.0,
                    y: stip.1,
                    accepts_drop: true,
                });

                if sb.items.len() > threshold {
                    let sx = stip.0 + sang.cos() * 34.0;
                    let sy = stip.1 + sang.sin() * 34.0;
                    layout.star_fruits.push(StarFruitNode {
                        target: StarSkyTarget::SubBranch(sb.id),
                        label: sb.name.clone(),
                        count: sb.items.len(),
                        x: sx,
                        y: sy,
                        twig_from: stip,
                        bloom_t: 0.44,
                    });
                } else if sb.items.is_empty() {
                    layout.buds.push(BudNode {
                        x: stip.0,
                        y: stip.1,
                        angle: sang,
                        bloom_t: 0.42,
                    });
                } else {
                    place_leaf_fan(
                        &sb.items,
                        stip,
                        sang,
                        0.42,
                        grow_upward,
                        safe_l,
                        safe_r,
                        safe_t,
                        safe_b,
                        &mut layout.leaves,
                    );
                }
            }
        }

        if !branch.items.is_empty() {
            let direct_tip = if sn > 0 {
                let mut ext_rng = SplitMix64::new(branch.id ^ 0x55AA);
                let ext = make_curved_segment(
                    tip,
                    ang,
                    54.0 * v_scale,
                    3.6,
                    1.8,
                    2,
                    0.28,
                    0.18,
                    &mut ext_rng,
                    None,
                    None,
                    false,
                    branch.is_imported_branch(),
                    false,
                );
                let p = ext.p1;
                layout.segments.push(ext);
                p
            } else {
                tip
            };

            if branch.items.len() > threshold {
                let sx = direct_tip.0 + ang.cos() * 36.0;
                let sy = direct_tip.1 + ang.sin() * 36.0;
                layout.star_fruits.push(StarFruitNode {
                    target: StarSkyTarget::MainBranch(branch.id),
                    label: branch.name.clone(),
                    count: branch.items.len(),
                    x: sx,
                    y: sy,
                    twig_from: direct_tip,
                    bloom_t: 0.44,
                });
            } else {
                place_leaf_fan(
                    &branch.items,
                    direct_tip,
                    ang,
                    0.42,
                    grow_upward,
                    safe_l,
                    safe_r,
                    safe_t,
                    safe_b,
                    &mut layout.leaves,
                );
            }
        } else if sn == 0 {
            layout.buds.push(BudNode {
                x: tip.0,
                y: tip.1,
                angle: ang,
                bloom_t: 0.36,
            });
        }
    }

    // Stage 2A: Progressive canopy bend inward if any side spills over safe bounds
    let (b_min_x, b_max_x, b_min_y, b_max_y) = compute_canopy_bounds(&layout);
    let mut max_dist = 1.0_f32;
    for seg in &layout.segments {
        max_dist = max_dist.max(((seg.p1.0 - anchor.0).powi(2) + (seg.p1.1 - anchor.1).powi(2)).sqrt());
    }
    for leaf in &layout.leaves {
        max_dist = max_dist.max(((leaf.x - anchor.0).powi(2) + (leaf.y - anchor.1).powi(2)).sqrt());
    }
    let bend_x = if b_max_x > safe_r && b_min_x > safe_l + (b_max_x - safe_r) * 0.5 {
        -(b_max_x - safe_r)
    } else if b_min_x < safe_l && b_max_x < safe_r - (safe_l - b_min_x) * 0.5 {
        safe_l - b_min_x
    } else {
        0.0
    };
    let bend_y = if b_min_y < safe_t && b_max_y < safe_b - (safe_t - b_min_y) * 0.5 {
        safe_t - b_min_y
    } else if b_max_y > safe_b && b_min_y > safe_t + (b_max_y - safe_b) * 0.5 {
        -(b_max_y - safe_b)
    } else {
        0.0
    };
    if bend_x.abs() > 1.0 || bend_y.abs() > 1.0 {
        transform_layout_points(&mut layout, |(px, py)| {
            let ratio = (((px - anchor.0).powi(2) + (py - anchor.1).powi(2)).sqrt() / max_dist)
                .clamp(0.0, 1.0);
            (px + bend_x * ratio, py + bend_y * ratio)
        });
    }

    // Stage 2B: Anchored uniform scale so the entire canopy fits inside [safe_l..safe_r, safe_t..safe_b]
    let (b_min_x, b_max_x, b_min_y, b_max_y) = compute_canopy_bounds(&layout);
    let mut fit_s = 1.0_f32;
    if b_min_x < safe_l && anchor.0 > b_min_x + 1.0 {
        fit_s = fit_s.min(((anchor.0 - safe_l).max(8.0)) / (anchor.0 - b_min_x));
    }
    if b_max_x > safe_r && b_max_x > anchor.0 + 1.0 {
        fit_s = fit_s.min(((safe_r - anchor.0).max(8.0)) / (b_max_x - anchor.0));
    }
    if b_min_y < safe_t && anchor.1 > b_min_y + 1.0 {
        fit_s = fit_s.min(((anchor.1 - safe_t).max(8.0)) / (anchor.1 - b_min_y));
    }
    if b_max_y > safe_b && b_max_y > anchor.1 + 1.0 {
        fit_s = fit_s.min(((safe_b - anchor.1).max(8.0)) / (b_max_y - anchor.1));
    }
    fit_s = fit_s.clamp(0.45, 1.0);
    if fit_s < 0.995 {
        transform_layout_points(&mut layout, |(px, py)| {
            (
                anchor.0 + (px - anchor.0) * fit_s,
                anchor.1 + (py - anchor.1) * fit_s,
            )
        });
        let leaf_r = (23.0 * fit_s.sqrt()).clamp(18.0, 23.0);
        for leaf in &mut layout.leaves {
            leaf.radius = leaf_r;
        }
    }

    // Stage 2C: Iterative pairwise repulsion + strict viewport clamping
    let min_leaf_dist = (64.0 * fit_s.sqrt()).clamp(46.0, 64.0);
    let total_nodes = layout.leaves.len() + layout.star_fruits.len();
    for _iter in 0..34 {
        for i in 0..total_nodes {
            for j in (i + 1)..total_nodes {
                let (xi, yi, ri) = if i < layout.leaves.len() {
                    (layout.leaves[i].x, layout.leaves[i].y, min_leaf_dist)
                } else {
                    let s = &layout.star_fruits[i - layout.leaves.len()];
                    (s.x, s.y, 64.0)
                };
                let (xj, yj, rj) = if j < layout.leaves.len() {
                    (layout.leaves[j].x, layout.leaves[j].y, min_leaf_dist)
                } else {
                    let s = &layout.star_fruits[j - layout.leaves.len()];
                    (s.x, s.y, 64.0)
                };
                let min_d = ri.max(rj);
                let mut dx = xj - xi;
                let mut dy = yj - yi;
                let mut dist = (dx * dx + dy * dy).sqrt();
                if dist < 0.001 {
                    dx = 1.0;
                    dy = 0.5;
                    dist = 1.118;
                }
                if dist < min_d {
                    let push = (min_d - dist) * 0.52;
                    let ux = dx / dist;
                    let uy = dy / dist;
                    if i < layout.leaves.len() {
                        layout.leaves[i].x -= ux * push;
                        layout.leaves[i].y -= uy * push;
                    } else {
                        let s = &mut layout.star_fruits[i - layout.leaves.len()];
                        s.x -= ux * push;
                        s.y -= uy * push;
                    }
                    if j < layout.leaves.len() {
                        layout.leaves[j].x += ux * push;
                        layout.leaves[j].y += uy * push;
                    } else {
                        let s = &mut layout.star_fruits[j - layout.leaves.len()];
                        s.x += ux * push;
                        s.y += uy * push;
                    }
                }
            }
        }

        for leaf in &mut layout.leaves {
            let dx = leaf.x - anchor.0;
            let dy = leaf.y - anchor.1;
            let d = (dx * dx + dy * dy).sqrt();
            if d < 70.0 && d > 0.01 {
                let push = (70.0 - d) * 0.35;
                leaf.x += (dx / d) * push;
                leaf.y += (dy / d) * push;
            }
            for seg in &layout.segments {
                if seg.label.is_some() && seg.label_always_visible {
                    let ldx = leaf.x - seg.label_pos.0;
                    let ldy = leaf.y - seg.label_pos.1;
                    let ld = (ldx * ldx + ldy * ldy).sqrt();
                    if ld < 44.0 && ld > 0.01 {
                        let push = (44.0 - ld) * 0.35;
                        leaf.x += (ldx / ld) * push;
                        leaf.y += (ldy / ld) * push;
                    }
                }
            }
            let (cx, cy) = clamp_rect(leaf.x, leaf.y, safe_l, safe_r, safe_t, safe_b);
            leaf.x = cx;
            leaf.y = cy;
        }
        for sf in &mut layout.star_fruits {
            let (cx, cy) = clamp_rect(sf.x, sf.y, safe_l, safe_r, safe_t, safe_b - 12.0);
            sf.x = cx;
            sf.y = cy;
        }
    }

    // Guarantee every branch segment, label pill, bud, and drop zone is strictly inside viewport
    let seg_l = 24.0_f32.min(safe_l);
    let seg_r = (work_w - 24.0_f32.min(safe_l)).max(seg_l + 60.0);
    let seg_t = 28.0_f32.min(safe_t);
    let seg_b = (work_h - 24.0).max(seg_t + 60.0);
    for (i, seg) in layout.segments.iter_mut().enumerate() {
        if i > 0 {
            seg.p0 = clamp_rect(seg.p0.0, seg.p0.1, seg_l, seg_r, seg_t, seg_b);
        }
        seg.c = clamp_rect(seg.c.0, seg.c.1, seg_l, seg_r, seg_t, seg_b);
        seg.p1 = clamp_rect(seg.p1.0, seg.p1.1, seg_l, seg_r, seg_t, seg_b);
        let lp = quad_bezier(seg.p0, seg.c, seg.p1, 0.56);
        seg.label_pos = clamp_rect(
            lp.0,
            lp.1,
            safe_l.max(46.0),
            safe_r.min(work_w - 46.0).max(safe_l.max(46.0)),
            seg_t,
            seg_b,
        );
    }
    for bud in &mut layout.buds {
        let p = clamp_rect(bud.x, bud.y, safe_l, safe_r, safe_t, safe_b);
        bud.x = p.0;
        bud.y = p.1;
    }
    for dz in &mut layout.drop_zones {
        let p = clamp_rect(dz.x, dz.y, seg_l, seg_r, seg_t, seg_b);
        dz.x = p.0;
        dz.y = p.1;
    }

    let mut max_t = 0.65_f32;
    for seg in &layout.segments {
        max_t = max_t.max(seg.t0 + seg.dur);
    }
    for l in &layout.leaves {
        max_t = max_t.max(l.bloom_t + 0.18);
    }
    for s in &layout.star_fruits {
        max_t = max_t.max(s.bloom_t + 0.18);
    }
    layout.total_dur = max_t;
    layout
}

#[derive(Debug, Clone)]
pub struct ConstellationGroup {
    pub title: String,
    pub center: (f32, f32),
    pub star_indices: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct SkyStar {
    pub item_id: u64,
    pub name: String,
    pub path: String,
    pub missing: bool,
    pub x: f32,
    pub y: f32,
    pub matches_search: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SkyLayout {
    pub title: String,
    pub stars: Vec<SkyStar>,
    pub constellations: Vec<ConstellationGroup>,
    pub match_count: usize,
}

fn alpha_bucket_label(name: &str) -> &'static str {
    let ch = name.chars().next().unwrap_or(' ');
    if ch.is_ascii_alphabetic() {
        let up = ch.to_ascii_uppercase();
        match up {
            'A'..='F' => "A – F",
            'G'..='M' => "G – M",
            'N'..='S' => "N – S",
            _ => "T – Z",
        }
    } else if ch.is_ascii_digit() {
        "0 – 9"
    } else {
        "中文 / 其他"
    }
}

fn push_alpha_bucketed_groups<'a>(
    items: &'a [LeafItem],
    raw_groups: &mut Vec<(String, Vec<&'a LeafItem>)>,
) {
    let mut sorted: Vec<&LeafItem> = items.iter().collect();
    sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    let buckets = ["0 – 9", "A – F", "G – M", "N – S", "T – Z", "中文 / 其他"];
    for bk in buckets {
        let chunk: Vec<&LeafItem> = sorted
            .iter()
            .copied()
            .filter(|it| alpha_bucket_label(&it.name) == bk)
            .collect();
        if !chunk.is_empty() {
            // Split very large buckets into sub-constellations of <= 12 stars
            if chunk.len() > 12 {
                for (ci, part) in chunk.chunks(12).enumerate() {
                    raw_groups.push((format!("{} ({})", bk, ci + 1), part.to_vec()));
                }
            } else {
                raw_groups.push((bk.to_string(), chunk));
            }
        }
    }
}

pub fn build_sky_layout(data: &AppData, target: StarSkyTarget, search_query: &str) -> SkyLayout {
    let mut raw_groups: Vec<(String, Vec<&LeafItem>)> = Vec::new();
    let mut title = String::from("星果夜空");

    match target {
        StarSkyTarget::MainBranch(bid) => {
            if let Some(b) = data.branches.iter().find(|b| b.id == bid) {
                title = format!("{} · 星空", b.name);
                if !b.items.is_empty() {
                    if b.items.len() > 12 {
                        push_alpha_bucketed_groups(&b.items, &mut raw_groups);
                    } else {
                        raw_groups.push((b.name.clone(), b.items.iter().collect()));
                    }
                }
                for sb in &b.sub_branches {
                    if !sb.items.is_empty() {
                        raw_groups.push((sb.name.clone(), sb.items.iter().collect()));
                    }
                }
            }
        }
        StarSkyTarget::SubBranch(sid) => {
            for b in &data.branches {
                if let Some(sb) = b.sub_branches.iter().find(|sb| sb.id == sid) {
                    title = format!("{} / {} · 星空", b.name, sb.name);
                    push_alpha_bucketed_groups(&sb.items, &mut raw_groups);
                    break;
                }
            }
        }
        StarSkyTarget::AllBranches => {
            title = "全树 · 星空".to_string();
            for b in &data.branches {
                if b.total_items() == 0 {
                    continue;
                }
                if !b.items.is_empty() {
                    let items: Vec<&LeafItem> = b.items.iter().collect();
                    for (ci, part) in items.chunks(12).enumerate() {
                        let lbl = if items.len() > 12 {
                            format!("{} ({})", b.name, ci + 1)
                        } else {
                            b.name.clone()
                        };
                        raw_groups.push((lbl, part.to_vec()));
                    }
                }
                for sb in &b.sub_branches {
                    if sb.items.is_empty() {
                        continue;
                    }
                    let items: Vec<&LeafItem> = sb.items.iter().collect();
                    for (ci, part) in items.chunks(12).enumerate() {
                        let lbl = if items.len() > 12 {
                            format!("{} / {} ({})", b.name, sb.name, ci + 1)
                        } else {
                            format!("{} / {}", b.name, sb.name)
                        };
                        raw_groups.push((lbl, part.to_vec()));
                    }
                }
            }
        }
    }

    let q = search_query.trim().to_lowercase();
    let mut layout = SkyLayout {
        title,
        ..Default::default()
    };

    if raw_groups.is_empty() {
        return layout;
    }

    let n_groups = raw_groups.len();
    let cols = (n_groups as f32).sqrt().ceil().max(1.0) as usize;
    let rows = (n_groups + cols - 1) / cols;
    let cell_w = 390.0_f32;
    let cell_h = 330.0_f32;

    for (gi, (gname, items)) in raw_groups.into_iter().enumerate() {
        let col = gi % cols;
        let row = gi / cols;
        let cx = (col as f32 - (cols as f32 - 1.0) * 0.5) * cell_w;
        let cy = (row as f32 - (rows as f32 - 1.0) * 0.5) * cell_h;

        let mut indices = Vec::with_capacity(items.len());
        let golden = 2.399_963_2_f32;
        for (ii, item) in items.into_iter().enumerate() {
            let r = if ii == 0 {
                0.0
            } else {
                54.0 + 38.0 * (ii as f32).sqrt()
            };
            let ang = ii as f32 * golden + (gi as f32 * 0.7);
            let sx = cx + r * ang.cos();
            let sy = cy + r * ang.sin() * 0.86;
            let matches = q.is_empty()
                || item.name.to_lowercase().contains(&q)
                || item.path.to_lowercase().contains(&q);
            if matches {
                layout.match_count += 1;
            }
            let star_idx = layout.stars.len();
            layout.stars.push(SkyStar {
                item_id: item.id,
                name: item.name.clone(),
                path: item.path.clone(),
                missing: item.missing,
                x: sx,
                y: sy,
                matches_search: matches,
            });
            indices.push(star_idx);
        }

        // Repulsion within constellation to guarantee zero icon/label overlap
        for _ in 0..16 {
            for a_idx in 0..indices.len() {
                for b_idx in (a_idx + 1)..indices.len() {
                    let ia = indices[a_idx];
                    let ib = indices[b_idx];
                    let dx = layout.stars[ib].x - layout.stars[ia].x;
                    let dy = layout.stars[ib].y - layout.stars[ia].y;
                    let dist = (dx * dx + dy * dy).sqrt().max(0.01);
                    if dist < 88.0 {
                        let push = (88.0 - dist) * 0.5;
                        let ux = dx / dist;
                        let uy = dy / dist;
                        layout.stars[ia].x -= ux * push;
                        layout.stars[ia].y -= uy * push;
                        layout.stars[ib].x += ux * push;
                        layout.stars[ib].y += uy * push;
                    }
                }
            }
        }

        layout.constellations.push(ConstellationGroup {
            title: gname,
            center: (cx, cy),
            star_indices: indices,
        });
    }

    layout
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DropTargetNode;

    #[test]
    fn deterministic_layout_equality() {
        let mut data = AppData::default();
        let b_id = data.default_user_branch_id();
        for i in 0..8 {
            data.add_item_to_target(
                &format!(r"C:\Tools\App{i}.exe"),
                DropTargetNode::MainBranch(b_id),
            );
        }
        let l1 = build_tree_layout(&data, 1600.0, 900.0, 1480.0, 820.0);
        let l2 = build_tree_layout(&data, 1600.0, 900.0, 1480.0, 820.0);
        assert_eq!(l1.leaves.len(), l2.leaves.len());
        for (a, b) in l1.leaves.iter().zip(l2.leaves.iter()) {
            assert!((a.x - b.x).abs() < 1e-4);
            assert!((a.y - b.y).abs() < 1e-4);
        }
    }

    #[test]
    fn zero_leaf_overlap_and_viewport_clamp() {
        let mut data = AppData::default();
        let b1 = data.default_user_branch_id();
        let b2 = data.add_branch("文档");
        for i in 0..14 {
            data.add_item_to_target(&format!(r"C:\Apps\A{i}.exe"), DropTargetNode::MainBranch(b1));
            data.add_item_to_target(&format!(r"C:\Docs\D{i}.pdf"), DropTargetNode::MainBranch(b2));
        }
        let layout = build_tree_layout(&data, 1280.0, 720.0, 1210.0, 660.0);
        assert_eq!(layout.leaves.len(), 28);

        for leaf in &layout.leaves {
            assert!(leaf.x >= 47.9 && leaf.x <= 1280.0 - 47.9);
            assert!(leaf.y >= 55.9 && leaf.y <= 720.0 - 47.9);
        }
        for i in 0..layout.leaves.len() {
            for j in (i + 1)..layout.leaves.len() {
                let d = ((layout.leaves[i].x - layout.leaves[j].x).powi(2)
                    + (layout.leaves[i].y - layout.leaves[j].y).powi(2))
                .sqrt();
                assert!(d >= 48.0, "leaves {i} and {j} overlapped: d={d}");
            }
        }
    }

    #[test]
    fn star_fruit_triggers_above_threshold_and_shows_default_branches() {
        let mut data = AppData::default();
        // Default state renders both "桌面" and "开始菜单" main branches with buds
        let layout_empty = build_tree_layout(&data, 1280.0, 720.0, 1100.0, 640.0);
        let main_labels: Vec<&str> = layout_empty
            .segments
            .iter()
            .filter_map(|s| s.label.as_deref())
            .collect();
        assert_eq!(main_labels, vec!["桌面", "开始菜单"]);
        assert_eq!(layout_empty.buds.len(), 2);

        let sm_id = data.ensure_inbox_branch(crate::model::InboxSource::StartMenu);
        for i in 0..16 {
            data.add_item_to_target(
                &format!(r"C:\Apps\Prog{i}.exe"),
                DropTargetNode::MainBranch(sm_id),
            );
        }
        let layout = build_tree_layout(&data, 1280.0, 720.0, 1100.0, 640.0);
        assert_eq!(layout.star_fruits.len(), 1);
        assert_eq!(layout.star_fruits[0].count, 16);
        assert_eq!(layout.leaves.len(), 0);

        let sky = build_sky_layout(&data, layout.star_fruits[0].target, "prog1");
        assert_eq!(sky.stars.len(), 16);
        assert!(sky.match_count >= 7); // Prog1, Prog10..Prog15
    }

    #[test]
    fn four_corners_and_compact_screen_never_clip() {
        let mut data = AppData::default();
        let b1 = data.default_user_branch_id();
        let b2 = data.add_branch("工作");
        let sb2 = data.add_sub_branch(b2, "开发").unwrap();
        let b3 = data.add_branch("学习");
        let b4 = data.add_branch("娱乐");

        for i in 0..7 {
            data.add_item_to_target(&format!(r"C:\Apps\App{i}.exe"), DropTargetNode::MainBranch(b1));
            data.add_item_to_target(&format!(r"C:\Dev\Tool{i}.exe"), DropTargetNode::SubBranch(sb2));
            data.add_item_to_target(&format!(r"C:\Docs\Doc{i}.pdf"), DropTargetNode::MainBranch(b3));
        }
        for i in 0..17 {
            data.add_item_to_target(&format!(r"C:\Games\G{i}.exe"), DropTargetNode::MainBranch(b4));
        }

        let (w, h) = (960.0_f32, 600.0_f32);
        let corners = [
            (56.0, 56.0),
            (w - 56.0, 56.0),
            (56.0, h - 48.0),
            (w - 56.0, h - 48.0),
        ];

        for (ax, ay) in corners {
            let layout = build_tree_layout(&data, w, h, ax, ay);
            for seg in &layout.segments {
                assert!(
                    seg.p1.0 >= 18.0 && seg.p1.0 <= w - 18.0 && seg.p1.1 >= 18.0 && seg.p1.1 <= h - 18.0,
                    "corner ({ax},{ay}) clipped seg p1 {:?}",
                    seg.p1
                );
                if seg.label.is_some() {
                    assert!(
                        seg.label_pos.0 >= 32.0
                            && seg.label_pos.0 <= w - 32.0
                            && seg.label_pos.1 >= 18.0
                            && seg.label_pos.1 <= h - 18.0,
                        "corner ({ax},{ay}) clipped label {:?}",
                        seg.label_pos
                    );
                }
            }
            for leaf in &layout.leaves {
                assert!(
                    leaf.x >= 28.0 && leaf.x <= w - 28.0 && leaf.y >= 28.0 && leaf.y <= h - 28.0,
                    "corner ({ax},{ay}) clipped leaf ({},{})",
                    leaf.x,
                    leaf.y
                );
            }
            for sf in &layout.star_fruits {
                assert!(
                    sf.x >= 32.0 && sf.x <= w - 32.0 && sf.y >= 32.0 && sf.y <= h - 32.0,
                    "corner ({ax},{ay}) clipped star fruit ({},{})",
                    sf.x,
                    sf.y
                );
            }
            for i in 0..layout.leaves.len() {
                for j in (i + 1)..layout.leaves.len() {
                    let d = ((layout.leaves[i].x - layout.leaves[j].x).powi(2)
                        + (layout.leaves[i].y - layout.leaves[j].y).powi(2))
                    .sqrt();
                    assert!(
                        d >= 44.0,
                        "corner ({ax},{ay}) leaf overlap {i}&{j}: d={d}"
                    );
                }
            }
        }
    }

    #[test]
    fn all_branches_sky_search() {
        let mut data = AppData::default();
        let b1 = data.default_user_branch_id();
        let b2 = data.add_branch("工作");
        data.add_item_to_target(r"C:\Apps\Notion.exe", DropTargetNode::MainBranch(b1));
        data.add_item_to_target(r"C:\Dev\VSCode.exe", DropTargetNode::MainBranch(b2));
        let sky = build_sky_layout(&data, StarSkyTarget::AllBranches, "vscode");
        assert_eq!(sky.stars.len(), 2);
        assert_eq!(sky.match_count, 1);
        assert_eq!(sky.constellations.len(), 2);
    }

    #[test]
    fn collapsed_main_branch_hides_children() {
        let mut data = AppData::default();
        let b1 = data.default_user_branch_id();
        let b2 = data.add_branch("工作");
        let sb = data.add_sub_branch(b2, "开发").unwrap();
        data.add_item_to_target(r"C:\Apps\Note.exe", DropTargetNode::MainBranch(b1));
        data.add_item_to_target(r"C:\Dev\Code.exe", DropTargetNode::SubBranch(sb));

        assert_eq!(data.toggle_branch_collapsed(b2), Some(true));
        let layout = build_tree_layout(&data, 1280.0, 720.0, 1100.0, 640.0);

        // Only b1's leaf should appear; b2's sub-branch & leaf are hidden behind collapsed main branch
        assert_eq!(layout.leaves.len(), 1);
        assert!(!layout
            .segments
            .iter()
            .any(|s| matches!(s.node_ref, Some(BranchRef::SubBranch(_)))));
        let b2_seg = layout
            .segments
            .iter()
            .find(|s| s.node_ref == Some(BranchRef::MainBranch(b2)))
            .unwrap();
        assert!(b2_seg.is_collapsed);
        assert!(b2_seg.label.as_deref().unwrap().contains("▸ 工作 (1)"));
    }

    #[test]
    fn custom_and_unlimited_star_threshold() {
        let mut data = AppData::default();
        let desk_id = data.ensure_inbox_branch(crate::model::InboxSource::Desktop);
        for i in 0..10 {
            data.add_item_to_target(
                &format!(r"C:\Apps\Item{i}.exe"),
                DropTargetNode::MainBranch(desk_id),
            );
        }

        // Threshold = 8 -> 10 items collapse into 1 Star Fruit
        data.settings.star_threshold = 8;
        let l_star = build_tree_layout(&data, 1280.0, 720.0, 1100.0, 640.0);
        assert_eq!(l_star.star_fruits.len(), 1);
        assert_eq!(l_star.star_fruits[0].count, 10);
        assert_eq!(l_star.leaves.len(), 0);

        // Threshold = 15 -> 10 items stay expanded as leaves
        data.settings.star_threshold = 15;
        let l_leaves = build_tree_layout(&data, 1280.0, 720.0, 1100.0, 640.0);
        assert_eq!(l_leaves.star_fruits.len(), 0);
        assert_eq!(l_leaves.leaves.len(), 10);

        // Threshold = 0 (unlimited) -> 35 items stay expanded inside viewport
        for i in 10..35 {
            data.add_item_to_target(
                &format!(r"C:\Apps\Item{i}.exe"),
                DropTargetNode::MainBranch(desk_id),
            );
        }
        data.settings.star_threshold = 0;
        let l_unlim = build_tree_layout(&data, 1280.0, 720.0, 1100.0, 640.0);
        assert_eq!(l_unlim.star_fruits.len(), 0);
        assert_eq!(l_unlim.leaves.len(), 35);
        for leaf in &l_unlim.leaves {
            assert!(leaf.x >= 28.0 && leaf.x <= 1280.0 - 28.0);
            assert!(leaf.y >= 28.0 && leaf.y <= 720.0 - 28.0);
        }
    }

    #[test]
    fn branch_labels_hidden_except_collapsed() {
        let mut data = AppData::default();
        let desk_id = data.ensure_inbox_branch(crate::model::InboxSource::Desktop);
        let work_id = data.add_branch("工作");
        let sub_id = data.add_sub_branch(work_id, "开发").unwrap();
        assert_eq!(data.toggle_branch_collapsed(desk_id), Some(true));

        data.settings.show_branch_labels = false;
        let layout = build_tree_layout(&data, 1280.0, 720.0, 1100.0, 640.0);

        let desk_seg = layout
            .segments
            .iter()
            .find(|s| s.node_ref == Some(BranchRef::MainBranch(desk_id)))
            .unwrap();
        assert!(desk_seg.label.is_some());
        assert!(desk_seg.label_always_visible);

        let work_seg = layout
            .segments
            .iter()
            .find(|s| s.node_ref == Some(BranchRef::MainBranch(work_id)))
            .unwrap();
        assert_eq!(work_seg.label.as_deref(), Some("工作"));
        assert!(!work_seg.label_always_visible);

        let sub_seg = layout
            .segments
            .iter()
            .find(|s| s.node_ref == Some(BranchRef::SubBranch(sub_id)))
            .unwrap();
        assert_eq!(sub_seg.label.as_deref(), Some("开发"));
        assert!(!sub_seg.label_always_visible);
    }

    #[test]
    fn main_branch_sky_splits_large_item_list_into_constellations() {
        let mut data = AppData::default();
        let sm_id = data.ensure_inbox_branch(crate::model::InboxSource::StartMenu);
        let names = [
            "Alpha", "Beta", "Gamma", "Hulu", "Intel", "Keeper", "Loom", "Node", "Open",
            "Python", "Rust", "Slack", "Terminal", "微信", "1Password",
        ];
        for (idx, nm) in names.iter().enumerate() {
            let id = data.alloc_id();
            let sm = data.branches.iter_mut().find(|b| b.id == sm_id).unwrap();
            sm.items.push(LeafItem {
                id,
                name: (*nm).into(),
                path: format!("shell:AppsFolder\\Vendor.{nm}_{idx}!App"),
                kind: ItemKind::AppShortcut,
                missing: false,
            });
        }

        let sky = build_sky_layout(&data, StarSkyTarget::MainBranch(sm_id), "vendor.wechat");
        assert_eq!(sky.stars.len(), 15);
        assert!(sky.constellations.len() >= 4);

        let sky_name = build_sky_layout(&data, StarSkyTarget::MainBranch(sm_id), "微信");
        assert_eq!(sky_name.match_count, 1);

        let sky_pkg = build_sky_layout(&data, StarSkyTarget::MainBranch(sm_id), "vendor.terminal");
        assert_eq!(sky_pkg.match_count, 1);
    }
}
