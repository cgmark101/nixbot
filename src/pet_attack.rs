//! The attack pet (a band 3 COS, such as a wolf): the bot gives it the monster the character fights.
//!
//! The game server makes an attack pet fight only when its owner orders it (OpenSRO server
//! `game/action/petcombat.go` admitPetAttack, `game/item/wire/coscommand.go` OpCosCommandRequest 0x769E;
//! the client sends it from `gameplay.ts`, 'cos-pet-attack' and 'cos-follow'). Left alone, the pet only
//! follows. The pickup pet (band 4) is never touched here (loot.rs).
//!
//! Settings (`profile.pet.attack`, the browser bot's keys and defaults): `on` (false), `recall` (true),
//! `radius` (15 metres, 3..50), `timeout` (3 s, 1..15), `resend` (5 s, 3..30). A game unit is a tenth of a metre.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::{
    bot::{Bot, Mode},
    cmd::{self, Frame},
    loot,
    refs::RefView,
    world::{Kind, World},
};

/// No two pet orders closer than this.
const ORDER_GAP: Duration = Duration::from_millis(700);
/// Between two targets, a far pet is called back at most this often.
const CALL_GAP: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PetAttackSettings {
    pub on: bool,
    /// Call the pet back before an order when it is farther than `radius` from the character.
    pub recall: bool,
    /// Metres.
    pub radius: u32,
    /// Seconds to wait for the pet to come back before the order is sent anyway.
    pub timeout: u32,
    /// Seconds between two orders for the same target.
    pub resend: u32,
}

impl Default for PetAttackSettings {
    fn default() -> Self {
        Self { on: false, recall: true, radius: 15, timeout: 3, resend: 5 }
    }
}

impl PetAttackSettings {
    pub fn from_profile(pr: &Value) -> Self {
        let a = &pr["pet"]["attack"];
        let d = Self::default();
        let n = |k: &str, lo: u32, hi: u32, d: u32| a[k].as_f64().map(|v| (v.round() as i64).clamp(lo as i64, hi as i64) as u32).unwrap_or(d);
        Self {
            on: a["on"].as_bool().unwrap_or(d.on),
            recall: a["recall"].as_bool().unwrap_or(d.recall),
            radius: n("radius", 3, 50, d.radius),
            timeout: n("timeout", 1, 15, d.timeout),
            resend: n("resend", 3, 30, d.resend),
        }
    }
}

/// What to send, and whether it is the first order for this target (the bot logs that one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Attack { pet: u32, target: u32, first: bool },
    Follow { pet: u32, target: Option<u32> },
}

/// What the attack pet's job remembers.
#[derive(Debug, Default)]
pub struct PetAttack {
    target: Option<u32>,
    last_order: Option<Instant>,
    last_attack: Option<Instant>,
    /// The pet was called back for this target: since when.
    calling: Option<Instant>,
    last_follow: Option<Instant>,
}

/// Our living attack pet: a band 3 record that is alive, with its entity (owned by us).
pub fn attack_pet(w: &World) -> Option<(u32, &crate::world::Entity)> {
    loot::attack_pet(w).map(|(g, _, e)| (g, e))
}

/// A monster the character may order the pet on.
fn attackable(w: &World, g: u32) -> bool {
    w.ents.get(&g).is_some_and(|e| e.kind == Kind::Monster && !e.dead && e.hp != Some(0) && e.attack_flags & 0x10 != 0)
}

impl PetAttack {
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// One look: the order to send now, if any. `active`: the bot is hunting in the world, alive, and no trip
    /// owns the character. `target`: the monster the bot fights now.
    pub fn step(&mut self, s: &PetAttackSettings, w: &World, active: bool, target: Option<u32>, now: Instant) -> Option<Order> {
        if !s.on || !active {
            self.reset();
            return None;
        }
        let Some((pet, pet_ent)) = attack_pet(w) else {
            // A pet that shows up later takes the target as if it were new.
            self.reset();
            return None;
        };
        let target = target.filter(|g| attackable(w, *g));
        if target != self.target {
            self.target = target;
            self.last_attack = None;
            self.calling = None;
        }
        if self.last_order.is_some_and(|t| now.saturating_duration_since(t) < ORDER_GAP) {
            return None;
        }
        // Unknown distance (another map space) counts as far.
        let far = s.recall && pet_ent.pos.dist(&w.me.pos).is_none_or(|d| d > s.radius as f32 * 10.0);
        let Some(g) = target else {
            if far && self.last_follow.is_none_or(|t| now.saturating_duration_since(t) >= CALL_GAP) {
                self.last_follow = Some(now);
                self.last_order = Some(now);
                return Some(Order::Follow { pet, target: None });
            }
            return None;
        };
        if far {
            match self.calling {
                None => {
                    self.calling = Some(now);
                    self.last_follow = Some(now);
                    self.last_order = Some(now);
                    return Some(Order::Follow { pet, target: Some(g) });
                }
                Some(t) if now.saturating_duration_since(t) < Duration::from_secs(s.timeout as u64) => return None,
                _ => {}
            }
        }
        if self.last_attack.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(s.resend as u64)) {
            let first = self.last_attack.is_none();
            self.last_attack = Some(now);
            self.last_order = Some(now);
            return Some(Order::Attack { pet, target: g, first });
        }
        None
    }
}

impl Bot {
    /// The pet order for this tick (after the tick's own decisions), none unless the setting is on.
    pub(crate) fn pet_attack_tick(&mut self, w: &World, refs: &RefView, now: Instant) -> Option<Frame> {
        let s = self.profile.pet_attack;
        // Hunting in the world; a walk, a journey, a weapon cycle or any town trip owns the character otherwise.
        let active = s.on
            && matches!(self.mode, Mode::Hunting)
            && self.walk.is_none()
            && self.travel.is_none()
            && self.swap.is_none()
            && !self.storage_mode
            && self.leave.is_none()
            && w.me.gid != 0
            && !w.need_ready
            && !w.me.dead
            && !w.combat.teleporting;
        let target = self.target;
        let order = self.pet_attack.step(&s, w, active, target, now)?;
        Some(match order {
            Order::Attack { pet, target, first } => {
                if first {
                    let name = self.name(w, refs, target);
                    self.event(format!("pet: attacking {name}"));
                }
                cmd::pet_attack(pet, target)
            }
            Order::Follow { pet, target } => {
                if target.is_some() {
                    self.event("pet: called back before the attack".into());
                }
                cmd::pet_follow(pet)
            }
        })
    }
}
