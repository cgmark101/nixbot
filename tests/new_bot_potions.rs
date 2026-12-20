//! SPEC 2: potions and pills, through the bot's tick on a built world.

use std::time::{Duration, Instant};

use nix_native::{
    bot::{Bot, Mode},
    cmd,
    profile::Profile,
    refs::{self, ItemRef, RefView},
    wire::Pos,
    world::{Slot, World},
};

const HP_SMALL: u32 = 8;
const HP_LARGE: u32 = 9;
const HP_PERCENT: u32 = 10;
const MP: u32 = 11;
const VIGOR: u32 = 12;
const PILL: u32 = 13;
const TF_HP: u32 = 0x08EC;
const TF_MP: u32 = 0x10EC;
const TF_VIGOR: u32 = 0x18EC;
const TF_PILL: u32 = 0x096C;
const ZOMBIE: u32 = 1 << 5;
const POISON: u32 = 1 << 3;

#[path = "common/test_data.rs"]
mod test_data;

fn temp_data() {
    test_data::own("new-potions");
    // SAFETY: every test in this binary sets the same value.
    unsafe { std::env::set_var("NIX_NAVDATA", "0") };
}

fn item(tf: u32, name: &str, params: [i64; 4]) -> ItemRef {
    ItemRef { type_flags: tf, name: name.into(), codename: "".into(), params, fields: Default::default() }
}

fn setup() -> (World, RefView, Profile) {
    temp_data();
    let mut r = RefView::new(refs::empty());
    r.local.items.insert(HP_SMALL, item(TF_HP, "HP potion (small)", [300, 0, 0, 0]));
    r.local.items.insert(HP_LARGE, item(TF_HP, "HP potion (large)", [800, 0, 0, 0]));
    r.local.items.insert(HP_PERCENT, item(TF_HP, "HP potion (percent)", [0, 40, 0, 0]));
    r.local.items.insert(MP, item(TF_MP, "MP potion", [0, 0, 300, 0]));
    r.local.items.insert(VIGOR, item(TF_VIGOR, "Vigor potion", [500, 0, 500, 0]));
    r.local.items.insert(PILL, item(TF_PILL, "Universal pill", [0, 0, 0, 0]));
    let mut w = World::default();
    w.me.gid = 100_003;
    w.me.name = "PotionTest".into();
    w.me.hp = 1000;
    w.me.max_hp = 1000;
    w.me.mp = 1000;
    w.me.max_mp = 1000;
    w.me.pos = Pos { region: 25256, x: 1000.0, y: 0.0, z: 450.0 };
    w.equipment_slots = 13;
    w.inventory_slots = 45;
    let mut p = Profile::default();
    p.center = Some(w.me.pos);
    p.hp_pct = Some(60);
    p.mp_pct = Some(40);
    p.normal_attack = false;
    p.travel = false;
    (w, r, p)
}

fn bag(w: &mut World, slot: u8, ref_id: u32, qty: u32) {
    w.bag.insert(slot, Slot { ref_id, qty, ..Default::default() });
}

fn uses(f: &[(u16, Vec<u8>)]) -> Vec<(u16, Vec<u8>)> {
    f.iter().filter(|x| x.0 == 0x75BD).cloned().collect()
}

#[test]
fn the_hp_mark_is_inclusive() {
    let (mut w, r, p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    for (hp, want) in [(500, true), (600, true), (610, false)] {
        w.me.hp = hp;
        let mut bot = Bot::new(p.clone(), w.me.pos);
        let f = bot.tick(&w, &r, None, Instant::now());
        assert_eq!(uses(&f), if want { vec![cmd::use_item(20, TF_HP)] } else { vec![] }, "HP {hp}");
    }
}

#[test]
fn a_receipt_locks_the_kind_and_an_open_use_locks_all() {
    let (mut w, r, p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 21, MP, 5);
    w.me.hp = 500;
    let mut bot = Bot::new(p.clone(), w.me.pos);
    let t0 = Instant::now();
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(20, TF_HP)]);
    // Answered at once without a lane from the server: the bot's own hold keeps the kind.
    w.combat.item_reply = Some((t0 + Duration::from_millis(50), true, 0));
    assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(500))).is_empty());
    assert_eq!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(1100))), vec![cmd::use_item(20, TF_HP)]);

    // Unanswered: nothing of any kind, MP low as well.
    let mut bot = Bot::new(p, w.me.pos);
    w.combat.item_reply = None;
    w.me.mp = 100;
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(20, TF_HP)]);
    for ms in [400, 1200, 3000, 6000] {
        assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(ms))).is_empty(), "{ms} ms");
    }
}

#[test]
fn the_receipts_lane_holds_the_kind() {
    let (mut w, r, p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    w.me.hp = 500;
    w.me.country = 1; // a 15 s lane
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(20, TF_HP)]);
    w.apply(0xB5BD, &[1, 20, 4, 0, 0xEC, 0x08], &r);
    for s in [1, 3, 10] {
        assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_secs(s))).is_empty(), "{s} s");
    }
}

#[test]
fn the_potion_delay_spaces_two_kinds() {
    let (mut w, r, p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 21, MP, 5);
    w.me.hp = 500;
    w.me.mp = 100;
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    // HP before MP.
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(20, TF_HP)]);
    w.combat.item_reply = Some((t0 + Duration::from_millis(20), true, 0));
    assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(200))).is_empty(), "within potion_delay_ms");
    assert_eq!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(400))), vec![cmd::use_item(21, TF_MP)]);
}

#[test]
fn vigor_covers_a_cooling_hp_lane_and_plain_potions_come_first() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 22, VIGOR, 5);
    p.vigor = Some((30, 0));
    w.me.hp = 250;
    let t0 = Instant::now();
    // Both can be used: the plain HP potion.
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(20, TF_HP)]);
    // The HP lane cools for 15 s: vigor.
    w.combat.potion_ready.insert(1, t0 + Duration::from_secs(15));
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(22, TF_VIGOR)]);
    assert!(bot.events.iter().any(|e| e.contains("vigor") && e.contains("25%") && e.contains("22")), "{:?}", bot.events);
    // No HP potion in the bag at all: vigor too.
    w.combat.potion_ready.clear();
    w.bag.remove(&20);
    let mut bot = Bot::new(p, w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(22, TF_VIGOR)]);
}

#[test]
fn a_zombie_drinks_no_hp_and_no_vigor() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 22, VIGOR, 5);
    p.vigor = Some((30, 30));
    w.me.abnormal = ZOMBIE;
    w.me.hp = 250;
    let t0 = Instant::now();
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert!(uses(&bot.tick(&w, &r, None, t0)).is_empty(), "{:?}", bot.events);
    // Low MP with only vigor: none; with an MP potion: that one.
    w.me.mp = 100;
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert!(uses(&bot.tick(&w, &r, None, t0)).is_empty(), "{:?}", bot.events);
    bag(&mut w, 21, MP, 5);
    let mut bot = Bot::new(p, w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(21, TF_MP)]);
}

#[test]
fn pills_cure_curable_states_only() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 23, PILL, 5);
    p.cure = true;
    let t0 = Instant::now();
    w.me.abnormal = POISON;
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(23, TF_PILL)]);
    assert!(bot.events.iter().any(|e| e.contains("0x8")), "the state bits: {:?}", bot.events);
    w.me.abnormal = POISON | (1 << 14);
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert!(uses(&bot.tick(&w, &r, None, t0)).is_empty());
    w.me.abnormal = ZOMBIE;
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert!(uses(&bot.tick(&w, &r, None, t0)).is_empty(), "zombie is not cured");
    // Low HP and poisoned: the HP potion first.
    w.me.abnormal = POISON;
    w.me.hp = 300;
    bag(&mut w, 20, HP_SMALL, 5);
    let mut bot = Bot::new(p, w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(20, TF_HP)]);
}

#[test]
fn which_potion() {
    let (mut w, r, mut p) = setup();
    w.me.hp = 300;
    let t0 = Instant::now();
    // Small and large: large.
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 25, HP_LARGE, 5);
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(25, TF_HP)]);
    // The player prefers the small one.
    p.prefer.insert("hp".into(), HP_SMALL);
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(20, TF_HP)]);
    // A preferred one that is not carried: the best one.
    p.prefer.insert("hp".into(), 999);
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(25, TF_HP)]);
    p.prefer.clear();
    // Two equal stacks: the first slot; an empty stack does not count.
    w.bag.clear();
    bag(&mut w, 18, HP_SMALL, 0);
    bag(&mut w, 30, HP_SMALL, 5);
    bag(&mut w, 22, HP_SMALL, 5);
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(22, TF_HP)]);
    // Equipment slots are not the bag.
    w.bag.clear();
    bag(&mut w, 5, HP_LARGE, 5);
    bag(&mut w, 30, HP_SMALL, 5);
    let mut bot = Bot::new(p.clone(), w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(30, TF_HP)]);
    // A percent potion worth 400 to this character beats a flat 300.
    w.bag.clear();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 26, HP_PERCENT, 5);
    let mut bot = Bot::new(p, w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(26, TF_HP)]);
}

#[test]
fn a_maximum_of_zero_is_full() {
    let (mut w, r, p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 21, MP, 5);
    w.me.hp = 0;
    w.me.max_hp = 0;
    w.me.mp = 0;
    w.me.max_mp = 0;
    let mut bot = Bot::new(p, w.me.pos);
    assert!(uses(&bot.tick(&w, &r, None, Instant::now())).is_empty());
}

#[test]
fn the_stops_without_the_town_round() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 22, VIGOR, 5);
    p.stop_no_hp_potion = true;
    // Out of HP potions, vigor still there: stops, and the reason is no full bag.
    let mut bot = Bot::new(p.clone(), w.me.pos);
    bot.tick(&w, &r, None, Instant::now());
    match &bot.mode {
        Mode::Parked(why) => assert!(!why.starts_with("inventory full"), "{why}"),
        m => panic!("{m:?} {:?}", bot.events),
    }
    // HP mark off: not.
    p.hp_pct = None;
    let mut bot = Bot::new(p.clone(), w.me.pos);
    bot.tick(&w, &r, None, Instant::now());
    assert_eq!(bot.mode, Mode::Hunting);
    // With an HP potion: not either.
    p.hp_pct = Some(60);
    bag(&mut w, 20, HP_SMALL, 5);
    let mut bot = Bot::new(p.clone(), w.me.pos);
    bot.tick(&w, &r, None, Instant::now());
    assert_eq!(bot.mode, Mode::Hunting);
    // The bag full, its switch on.
    p.stop_no_hp_potion = false;
    p.stop_inv_full = true;
    for s in 13..45 {
        w.bag.entry(s).or_insert(Slot { ref_id: HP_SMALL, qty: 1, ..Default::default() });
    }
    let mut bot = Bot::new(p.clone(), w.me.pos);
    bot.tick(&w, &r, None, Instant::now());
    match &bot.mode {
        Mode::Parked(why) => assert!(why.starts_with("inventory full"), "{why}"),
        m => panic!("{m:?}"),
    }
    assert!(bot.status(&w, &r).starts_with("parked (inventory full"));
    // One slot free: hunting.
    w.bag.remove(&44);
    let mut bot = Bot::new(p, w.me.pos);
    bot.tick(&w, &r, None, Instant::now());
    assert_eq!(bot.mode, Mode::Hunting);
}

#[test]
fn vigor_for_hp_comes_before_an_mp_potion() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 21, MP, 5);
    bag(&mut w, 22, VIGOR, 5);
    p.vigor = Some((30, 0));
    w.me.hp = 250;
    w.me.mp = 100;
    let t0 = Instant::now();
    w.combat.potion_ready.insert(1, t0 + Duration::from_secs(15));
    let mut bot = Bot::new(p, w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(22, TF_VIGOR)]);
}

#[test]
fn a_pill_starts_the_potion_delay() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 20, HP_SMALL, 5);
    bag(&mut w, 23, PILL, 5);
    p.cure = true;
    p.potion_delay_ms = 1000;
    w.me.abnormal = POISON;
    let t0 = Instant::now();
    let mut bot = Bot::new(p, w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(23, TF_PILL)]);
    // Answered; then HP drops.
    w.combat.item_reply = Some((t0 + Duration::from_millis(20), true, 0));
    w.me.abnormal = 0;
    w.me.hp = 300;
    assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(500))).is_empty(), "within potion_delay_ms of the pill");
    assert_eq!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(1000))), vec![cmd::use_item(20, TF_HP)]);
}

#[test]
fn uncurable_high_bits_like_combustion_never_use_cure_pills() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 23, PILL, 5);
    p.cure = true;
    let t0 = Instant::now();
    for state in [0x40000u32, 1 << 6, 1 << 12, 1 << 15, 0x20_0000, 0x40_0000] {
        w.me.abnormal = state;
        let mut bot = Bot::new(p.clone(), w.me.pos);
        assert!(uses(&bot.tick(&w, &r, None, t0)).is_empty(), "state {state:#x} should not trigger cure pill");
    }
    // Combustion combined with Poison cures only Poison (event logs 0x8, not 0x40008).
    w.me.abnormal = 0x40000 | POISON;
    let mut bot = Bot::new(p, w.me.pos);
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(23, TF_PILL)]);
    assert!(bot.events.iter().any(|e| e.contains("states 0x8")), "{:?}", bot.events);
    w.combat.item_reply = Some((t0 + Duration::from_millis(50), true, 0));
    w.me.abnormal = 0x40000;
    assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(1100))).is_empty());
}

#[test]
fn stubborn_curable_bit_backs_off_after_two_tries_and_resets_when_cleared() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 23, PILL, 10);
    p.cure = true;
    let t0 = Instant::now();
    let bind = 1u32 << 7;
    w.me.abnormal = bind;
    let mut bot = Bot::new(p, w.me.pos);

    // Two ineffective tries (receipt succeeds, bit remains set) back off that bit for 60 s.
    assert_eq!(uses(&bot.tick(&w, &r, None, t0)), vec![cmd::use_item(23, TF_PILL)]);
    w.combat.item_reply = Some((t0 + Duration::from_millis(50), true, 0));
    assert_eq!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(1100))), vec![cmd::use_item(23, TF_PILL)]);
    w.combat.item_reply = Some((t0 + Duration::from_millis(1150), true, 0));
    for s in 2..60u64 {
        assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_secs(s))).is_empty(), "{s} s");
    }
    let backoff_events: Vec<&String> = bot.events.iter().filter(|e| e.contains("backing off 60 s")).collect();
    assert_eq!(backoff_events.len(), 1, "{:?}", bot.events);

    // Another curable state (Poison) is still cured while Bind is suppressed.
    w.me.abnormal = bind | POISON;
    assert_eq!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_secs(10))), vec![cmd::use_item(23, TF_PILL)]);
    w.combat.item_reply = Some((t0 + Duration::from_secs(10) + Duration::from_millis(50), true, 0));

    // Once Bind clears and later reappears, it is curable immediately again.
    w.me.abnormal = 0;
    assert!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_secs(12))).is_empty());
    w.me.abnormal = bind;
    assert_eq!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_secs(13))), vec![cmd::use_item(23, TF_PILL)]);
}

#[test]
fn multi_state_progress_does_not_trigger_cure_backoff() {
    let (mut w, r, mut p) = setup();
    bag(&mut w, 23, PILL, 10);
    p.cure = true;
    let t0 = Instant::now();
    let mut bot = Bot::new(p, w.me.pos);
    w.me.abnormal = (1 << 0) | (1 << 3) | (1 << 4);
    for (step, remaining) in [(0u64, (1 << 3) | (1 << 4)), (1100, 1 << 4), (2200, 0)] {
        assert_eq!(uses(&bot.tick(&w, &r, None, t0 + Duration::from_millis(step))), vec![cmd::use_item(23, TF_PILL)], "step {step}");
        w.combat.item_reply = Some((t0 + Duration::from_millis(step + 50), true, 0));
        w.me.abnormal = remaining;
    }
    assert!(!bot.events.iter().any(|e| e.contains("backing off")), "{:?}", bot.events);
}
