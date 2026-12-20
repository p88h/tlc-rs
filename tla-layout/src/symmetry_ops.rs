use std::cmp::Ordering;

use crate::error::LayoutError;
use crate::symmetry::TypePerm;
use crate::types::{FiniteType, Kind};

fn check_subset_bounds(slots: &[u64], len: usize) -> Result<(), LayoutError> {
    let words = len.div_ceil(64);
    if slots.len() != words {
        return Err(LayoutError::Outside("subset slot width mismatch".into()));
    }
    let rem = len % 64;
    if rem != 0 && words > 0 {
        let mask = (1u64 << rem) - 1;
        if slots[words - 1] & !mask != 0 {
            return Err(LayoutError::Outside("subset bit out of range".into()));
        }
    }
    Ok(())
}

#[inline]
fn subset_bit(slots: &[u64], pos: usize) -> bool {
    (slots[pos / 64] >> (pos % 64)) & 1 == 1
}

#[inline]
fn map_enum(idx: u64, perm: &TypePerm, limit: usize) -> Result<u32, LayoutError> {
    if idx as usize >= limit {
        return Err(LayoutError::Outside(format!("universe index {idx}")));
    }
    match perm {
        TypePerm::Fixed => Ok(idx as u32),
        TypePerm::Enum(fwd) => Ok(fwd[idx as usize]),
        _ => Err(LayoutError::Unsupported("invalid enum symmetry map".into())),
    }
}

#[inline]
fn subset_inv_pos(perm: &TypePerm, dst: usize) -> Result<usize, LayoutError> {
    match perm {
        TypePerm::Fixed => Ok(dst),
        TypePerm::Subset(inv) => Ok(inv[dst] as usize),
        _ => Err(LayoutError::Unsupported(
            "invalid subset symmetry map".into(),
        )),
    }
}

fn fcn_parts(perm: &TypePerm) -> Result<(Option<&[u32]>, &TypePerm), LayoutError> {
    match perm {
        TypePerm::Fixed => Ok((None, &TypePerm::Fixed)),
        TypePerm::Fcn {
            inv_domain, range, ..
        } => Ok((inv_domain.as_deref(), range.as_ref())),
        _ => Err(LayoutError::Unsupported(
            "invalid function symmetry map".into(),
        )),
    }
}

fn child_perms(perm: &TypePerm, count: usize) -> Result<&[TypePerm], LayoutError> {
    match perm {
        TypePerm::Record(children) | TypePerm::Tuple(children) | TypePerm::Union(children)
            if children.len() == count =>
        {
            Ok(children)
        }
        _ => Err(LayoutError::Unsupported(
            "invalid composite symmetry map".into(),
        )),
    }
}

fn compare_children<'a>(
    a: &[u64],
    pa: &TypePerm,
    b: &[u64],
    pb: &TypePerm,
    items: impl ExactSizeIterator<Item = &'a FiniteType>,
) -> Result<Ordering, LayoutError> {
    let count = items.len();
    let children_a = if pa.is_fixed() {
        None
    } else {
        Some(child_perms(pa, count)?)
    };
    let children_b = if pb.is_fixed() {
        None
    } else {
        Some(child_perms(pb, count)?)
    };
    let mut at = 0usize;
    for (idx, ty) in items.enumerate() {
        let next = at + ty.slots();
        let ea = children_a.map_or(&TypePerm::Fixed, |c| &c[idx]);
        let eb = children_b.map_or(&TypePerm::Fixed, |c| &c[idx]);
        let cmp = compare_type(&a[at..next], ea, &b[at..next], eb, ty)?;
        if cmp != Ordering::Equal {
            return Ok(cmp);
        }
        at = next;
    }
    Ok(Ordering::Equal)
}

pub(crate) fn compare_type(
    a: &[u64],
    pa: &TypePerm,
    b: &[u64],
    pb: &TypePerm,
    ty: &FiniteType,
) -> Result<Ordering, LayoutError> {
    if std::ptr::eq(a.as_ptr(), b.as_ptr()) && pa.is_fixed() && pb.is_fixed() {
        return Ok(Ordering::Equal);
    }
    match ty.kind() {
        Kind::Bool => Ok((a[0] != 0).cmp(&(b[0] != 0))),
        Kind::Int { .. } => Ok((a[0] as i64 as i32).cmp(&(b[0] as i64 as i32))),
        Kind::Enum(universe) => {
            let ma = map_enum(a[0], pa, universe.len())?;
            let mb = map_enum(b[0], pb, universe.len())?;
            Ok(ma.cmp(&mb))
        }
        Kind::Subset { members, .. } => {
            let len = members.len();
            check_subset_bounds(a, len)?;
            check_subset_bounds(b, len)?;
            let ca: u32 = a.iter().map(|w| w.count_ones()).sum();
            let cb: u32 = b.iter().map(|w| w.count_ones()).sum();
            let card_cmp = ca.cmp(&cb);
            if card_cmp != Ordering::Equal {
                return Ok(card_cmp);
            }
            for dst in 0..len {
                let ba = subset_bit(a, subset_inv_pos(pa, dst)?);
                let bb = subset_bit(b, subset_inv_pos(pb, dst)?);
                if ba != bb {
                    return Ok(if ba {
                        Ordering::Less
                    } else {
                        Ordering::Greater
                    });
                }
            }
            Ok(Ordering::Equal)
        }
        Kind::Fcn { domain, range } => {
            let (inv_a, range_pa) = fcn_parts(pa)?;
            let (inv_b, range_pb) = fcn_parts(pb)?;
            let width = range.slots();
            for dst in 0..domain.len() {
                let pos_a = inv_a.map_or(dst, |m| m[dst] as usize);
                let pos_b = inv_b.map_or(dst, |m| m[dst] as usize);
                let cmp = compare_type(
                    &a[pos_a * width..(pos_a + 1) * width],
                    range_pa,
                    &b[pos_b * width..(pos_b + 1) * width],
                    range_pb,
                    range,
                )?;
                if cmp != Ordering::Equal {
                    return Ok(cmp);
                }
            }
            Ok(Ordering::Equal)
        }
        Kind::Record(fields) => compare_children(a, pa, b, pb, fields.iter().map(|f| &f.ty)),
        Kind::Tuple(elems) => compare_children(a, pa, b, pb, elems.iter()),
        Kind::Seq { elem, cap } => {
            let la = a[0] as usize;
            let lb = b[0] as usize;
            if la > *cap || lb > *cap {
                return Err(LayoutError::Outside(format!("sequence length {la}/{lb}")));
            }
            let len_cmp = la.cmp(&lb);
            if len_cmp != Ordering::Equal {
                return Ok(len_cmp);
            }
            let width = elem.slots();
            let ea = match pa {
                TypePerm::Fixed => &TypePerm::Fixed,
                TypePerm::Seq { elem, .. } => elem.as_ref(),
                _ => return Err(LayoutError::Unsupported("invalid seq symmetry map".into())),
            };
            let eb = match pb {
                TypePerm::Fixed => &TypePerm::Fixed,
                TypePerm::Seq { elem, .. } => elem.as_ref(),
                _ => return Err(LayoutError::Unsupported("invalid seq symmetry map".into())),
            };
            for pos in 0..la {
                let from = 1 + pos * width;
                let cmp =
                    compare_type(&a[from..from + width], ea, &b[from..from + width], eb, elem)?;
                if cmp != Ordering::Equal {
                    return Ok(cmp);
                }
            }
            Ok(Ordering::Equal)
        }
        Kind::Union(variants) => {
            let ta = a[0] as usize;
            let tb = b[0] as usize;
            if ta >= variants.len() || tb >= variants.len() {
                return Err(LayoutError::Outside(format!("union tag {ta}/{tb}")));
            }
            if ta == tb {
                let variant = &variants[ta];
                let va = if pa.is_fixed() {
                    &TypePerm::Fixed
                } else {
                    &child_perms(pa, variants.len())?[ta]
                };
                let vb = if pb.is_fixed() {
                    &TypePerm::Fixed
                } else {
                    &child_perms(pb, variants.len())?[tb]
                };
                return compare_type(
                    &a[1..=variant.slots()],
                    va,
                    &b[1..=variant.slots()],
                    vb,
                    variant,
                );
            }
            let mut buf_a = vec![0u64; ty.slots()];
            let mut buf_b = vec![0u64; ty.slots()];
            apply_type(a, pa, ty, &mut buf_a)?;
            apply_type(b, pb, ty, &mut buf_b)?;
            let val_a = ty.decode(&buf_a)?;
            let val_b = ty.decode(&buf_b)?;
            Ok(val_a.compare_to(&val_b)?.cmp(&0))
        }
    }
}

pub(crate) fn apply_type(
    src: &[u64],
    perm: &TypePerm,
    ty: &FiniteType,
    dst: &mut [u64],
) -> Result<(), LayoutError> {
    if perm.is_fixed() {
        dst.copy_from_slice(src);
        return Ok(());
    }
    match (ty.kind(), perm) {
        (Kind::Enum(universe), TypePerm::Enum(fwd)) => {
            let idx = src[0] as usize;
            if idx >= universe.len() {
                return Err(LayoutError::Outside(format!("universe index {idx}")));
            }
            dst[0] = u64::from(fwd[idx]);
            Ok(())
        }
        (Kind::Subset { members, .. }, TypePerm::Subset(inv)) => {
            check_subset_bounds(src, members.len())?;
            dst.fill(0);
            for (bit_dst, &bit_src) in inv.iter().enumerate() {
                if subset_bit(src, bit_src as usize) {
                    dst[bit_dst / 64] |= 1u64 << (bit_dst % 64);
                }
            }
            Ok(())
        }
        (
            Kind::Fcn { domain, range },
            TypePerm::Fcn {
                inv_domain,
                width,
                range: range_perm,
            },
        ) => {
            for pos in 0..domain.len() {
                let from = inv_domain.as_deref().map_or(pos, |m| m[pos] as usize) * *width;
                let to = pos * *width;
                apply_type(
                    &src[from..from + *width],
                    range_perm,
                    range,
                    &mut dst[to..to + *width],
                )?;
            }
            Ok(())
        }
        (Kind::Record(fields), TypePerm::Record(children)) => {
            let mut at = 0usize;
            for (field, child) in fields.iter().zip(children.iter()) {
                let next = at + field.ty.slots();
                apply_type(&src[at..next], child, &field.ty, &mut dst[at..next])?;
                at = next;
            }
            Ok(())
        }
        (Kind::Tuple(elems), TypePerm::Tuple(children)) => {
            let mut at = 0usize;
            for (elem, child) in elems.iter().zip(children.iter()) {
                let next = at + elem.slots();
                apply_type(&src[at..next], child, elem, &mut dst[at..next])?;
                at = next;
            }
            Ok(())
        }
        (Kind::Seq { elem, cap }, TypePerm::Seq { width, elem: child }) => {
            let len = src[0] as usize;
            if len > *cap {
                return Err(LayoutError::Outside(format!("sequence length {len}")));
            }
            dst.fill(0);
            dst[0] = src[0];
            for pos in 0..len {
                let from = 1 + pos * *width;
                apply_type(
                    &src[from..from + *width],
                    child,
                    elem,
                    &mut dst[from..from + *width],
                )?;
            }
            Ok(())
        }
        (Kind::Union(variants), TypePerm::Union(children)) => {
            let tag = src[0] as usize;
            if tag >= variants.len() {
                return Err(LayoutError::Outside(format!("union tag {tag}")));
            }
            dst.fill(0);
            dst[0] = src[0];
            let variant = &variants[tag];
            apply_type(
                &src[1..=variant.slots()],
                &children[tag],
                variant,
                &mut dst[1..=variant.slots()],
            )
        }
        _ => Err(LayoutError::Unsupported("mismatched symmetry map".into())),
    }
}
