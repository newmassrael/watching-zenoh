// SCE-GENERATED — DO NOT EDIT
// source-hash: 49ac00d453399946a5957e31b27b5f148009d0aff789ce04320fc99aa7cc0b9c
// source: keyexpr_walk.scxml
// SCE-MAP: keyexpr_walk.scxml:43 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="algorithm")
// Runtime: sce_forge_runtime
// Do not edit — regenerate from the source SCXML file.
//
// RFC §synth-5-A: pure synchronous function with bounded loops. Free
// function, no instance state. `#![no_std]`-clean when no `bytes`
// parameter (this fixture: no_std_clean = false).

use super::keyexpr_step_schema;
use super::keyexpr_tail_schema;
use super::keyexpr_chunk_end;
use super::keyexpr_chunk_kind;
use super::keyexpr_chunk_relate;
use super::keyexpr_tail;
use super::keyexpr_chunks_on;

/// The digest of the document this unit is generated from (docs/adr/0174): a unit
/// that names this one by its path is held to it where the two are compiled.
#[allow(dead_code)]
pub const SCE_DOCUMENT_DIGEST: u64 = 0x49ac00d453399946;

#[allow(clippy::all)]
#[allow(unused_assignments)]
pub fn keyexpr_walk(p: &[u8], p_from: u32, t: &[u8], t_from: u32, relation: u8, wild_single: bool, wild_double: bool, wild_dsl: bool) -> keyexpr_step_schema::KeyexprStepSchemaPayload {
    let refused = keyexpr_step_schema::KeyexprStepSchemaPayload { answer: 0, p_at: 0, t_at: 0 };
    let pn: u32 = p.len() as u32;
    let tn: u32 = t.len() as u32;
    let mut ps: u32 = p_from;
    let mut ts: u32 = t_from;
    let mut pe: u32 = keyexpr_chunk_end::keyexpr_chunk_end(p, ps);
    let mut te: u32 = keyexpr_chunk_end::keyexpr_chunk_end(t, ts);
    let mut frame: bool = false;
    let mut frame_ps: u32 = 0;
    let mut frame_ts: u32 = 0;
    while (ts as usize) < t.len() {
        if ts == te || (ps as usize) < p.len() && ps == pe {
            return refused;
        }
        let mut pkind: u8 = keyexpr_chunk_kind::keyexpr_chunk_kind(p, ps, pe);
        let mut tkind: u8 = keyexpr_chunk_kind::keyexpr_chunk_kind(t, ts, te);
        let mut ps_on: u32 = pn;
        let mut ts_on: u32 = tn;
        let mut p_slash: bool = false;
        let mut t_slash: bool = false;
        let t_star: bool = wild_double && tkind == 2 && relation != 0;
        if t_star && relation == 1 {
            let p_tail: keyexpr_tail_schema::KeyexprTailSchemaPayload = keyexpr_tail::keyexpr_tail(p, if frame { frame_ps } else { ps });
            let t_tail: keyexpr_tail_schema::KeyexprTailSchemaPayload = keyexpr_tail::keyexpr_tail(t, ts);
            if !p_tail.whole || !t_tail.whole {
                return refused;
            }
            if !p_tail.star && !frame {
                let swapped = keyexpr_step_schema::KeyexprStepSchemaPayload { answer: 2, p_at: ps, t_at: ts };
                return swapped;
            }
            frame = false;
            ps_on = keyexpr_chunks_on::keyexpr_chunks_on(p, p_tail.start, u32::saturating_sub(p_tail.chunks, t_tail.chunks));
            ts_on = keyexpr_chunks_on::keyexpr_chunks_on(t, t_tail.start, u32::saturating_sub(t_tail.chunks, p_tail.chunks));
        } else {
            if t_star && wild_single && pkind == 1 {
                let mut over: u32 = ps;
                let mut over_end: u32 = pe;
                while pkind == 1 {
                    over = pn;
                    if (over_end as usize) < p.len() {
                        over = sce_forge_runtime::algorithm::proven::u32::add(over_end, 1);
                    }
                    over_end = keyexpr_chunk_end::keyexpr_chunk_end(p, over);
                    pkind = keyexpr_chunk_kind::keyexpr_chunk_kind(p, over, over_end);
                }
                if pkind == 2 {
                    let mut owed: u32 = u32::saturating_sub(over, ps);
                    while owed > 0 {
                        if ts == te || tkind == 3 {
                            return refused;
                        }
                        if tkind != 2 {
                            owed = u32::saturating_sub(owed, 2);
                        }
                        ts = tn;
                        if (te as usize) < t.len() {
                            ts = sce_forge_runtime::algorithm::proven::u32::add(te, 1);
                            if ts as usize == t.len() {
                                return refused;
                            }
                        }
                        te = keyexpr_chunk_end::keyexpr_chunk_end(t, ts);
                        tkind = keyexpr_chunk_kind::keyexpr_chunk_kind(t, ts, te);
                    }
                    ps = over;
                    pe = over_end;
                }
            }
            let star_star: bool = wild_double && pkind == 2;
            let mut take: bool = false;
            if (ps as usize) < p.len() && !star_star && !t_star {
                if wild_single && (pkind == 1 || tkind == 1 && relation != 0) {
                    take = if pkind == 1 { tkind != 3 } else { relation == 1 && pkind != 3 };
                } else {
                    take = keyexpr_chunk_relate::keyexpr_chunk_relate(p, ps, pe, t, ts, te, relation, wild_dsl);
                }
            }
            if take || (ps as usize) < p.len() && star_star {
                if (pe as usize) < p.len() {
                    ps_on = sce_forge_runtime::algorithm::proven::u32::add(pe, 1);
                    p_slash = true;
                }
                if take {
                    if (te as usize) < t.len() {
                        ts_on = sce_forge_runtime::algorithm::proven::u32::add(te, 1);
                        t_slash = true;
                    }
                    if tkind == 3 {
                        frame = false;
                    }
                } else {
                    ts_on = ts;
                    frame = true;
                    frame_ps = ps_on;
                    frame_ts = ts;
                }
            } else {
                if !frame {
                    return refused;
                }
                let fe: u32 = keyexpr_chunk_end::keyexpr_chunk_end(t, frame_ts);
                if keyexpr_chunk_kind::keyexpr_chunk_kind(t, frame_ts, fe) == 3 {
                    return refused;
                }
                if (fe as usize) < t.len() {
                    ts_on = sce_forge_runtime::algorithm::proven::u32::add(fe, 1);
                    t_slash = true;
                }
                frame_ts = ts_on;
                ps_on = frame_ps;
            }
        }
        if p_slash && ps_on as usize == p.len() || t_slash && ts_on as usize == t.len() {
            return refused;
        }
        ps = ps_on;
        pe = keyexpr_chunk_end::keyexpr_chunk_end(p, ps);
        ts = ts_on;
        te = keyexpr_chunk_end::keyexpr_chunk_end(t, ts);
    }
    while (ps as usize) < p.len() {
        if !(wild_double && keyexpr_chunk_kind::keyexpr_chunk_kind(p, ps, pe) == 2) {
            return refused;
        }
        ps = pn;
        if (pe as usize) < p.len() {
            ps = sce_forge_runtime::algorithm::proven::u32::add(pe, 1);
            if ps as usize == p.len() {
                return refused;
            }
            pe = keyexpr_chunk_end::keyexpr_chunk_end(p, ps);
        }
    }
    let related = keyexpr_step_schema::KeyexprStepSchemaPayload { answer: 1, p_at: ps, t_at: ts };
    return related;
}