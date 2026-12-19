//! The attack pet: the orders the bot gives it (pet_attack.rs), through the bot's tick on a built world.

use std::time::{Duration, Instant};

use nix_native::{
    bot::{Bot, Mode},
    cmd,
    pet_attack::PetAttackSettings,
    profile::Profile,
    profile_edit,
    refs::{self, ObjRef, RefView, SkillRef},
    walk::Walk,
    wire::Pos,
    world::{Entity, Kind, Pet, World},
};
use serde_json::json;

const ME: u32 = 100_003;
const A: u32 = 400_001;
const B: u32 = 400_002;
const PET: u32 = 500_001;
const PICKUP: u32 = 500_002;
const STRIKE: u32 = 8769;
const WOLF: u32 = 2200;

type Frame = (u16, Vec<u8>);

#[path = "common/test_data.rs"]
mod test_data;

fn at(x: f32) -> Pos {
    Pos { region: 25256, x, y: 0.0, z: 450.0 }
}

fn monster(x: f32) -> Entity {
    Entity { ref_id: 1933, kind: Kind::Monster, pos: at(x), name: None, hp: Some(54), dead: false, rarity: 0, aux: 0, attack_flags: 0x10, immobile: false, gold: 0, owner: None, owner_gid: None }
}

fn cos(x: f32, owner: u32) -> Entity {
    Entity { ref_id: WOLF, kind: Kind::Cos, pos: at(x), name: None, hp: Some(100), dead: false, rarity: 0, aux: 0, attack_flags: 0, immobile: false, gold: 0, owner: None, owner_gid: Some(owner) }
}

fn add_pet(w: &mut World, gid: u32, band: u32, x: f32) {
    w.pets.insert(gid, Pet { ref_id: WOLF, band, hp: 100, capacity: 0, dead: false, ..Default::default() });
    w.ents.insert(gid, cos(x, ME));
}

fn setup(on: bool) -> (World, RefView, Profile) {
    test_data::own("new-pet-attack");
    // SAFETY: every test in this binary sets the same value.
    unsafe { std::env::set_var("NIX_NAVDATA", "0") };
    let mut r = RefView::new(refs::empty());
    r.local.objs.insert(1933, ObjRef { kind: "monster".into(), tid_word: 198, name: "Mangyang".into(), codename: "".into(), level: 10 });
    r.local.skills.insert(STRIKE, SkillRef { group: 527, level: 3, name: "Strike".into(), target_required: true, action_ms: 500, mp: 10, ..Default::default() });
    let mut w = World::default();
    w.me.gid = ME;
    w.me.name = "PetTest".into();
    w.me.hp = 1000;
    w.me.max_hp = 1000;
    w.me.mp = 500;
    w.me.max_mp = 500;
    w.me.pos = at(1000.0);
    w.equipment_slots = 13;
    w.inventory_slots = 45;
    w.combat.learned = vec![STRIKE];
    w.ents.insert(A, monster(1050.0));
    let mut p = Profile::default();
    p.center = Some(w.me.pos);
    p.hp_pct = None;
    p.mp_pct = None;
    p.travel = false;
    p.normal_attack = false;
    p.rotations.insert("normal".into(), vec![(STRIKE, 527)]);
    p.pet_attack = PetAttackSettings { on, ..Default::default() };
    (w, r, p)
}

fn orders(f: &[Frame]) -> Vec<Frame> {
    f.iter().filter(|x| x.0 == 0x769E).cloned().collect()
}

fn ms(t: Instant, n: u64) -> Instant {
    t + Duration::from_millis(n)
}

#[test]
fn the_frames() {
    assert_eq!(cmd::pet_attack(0x0102_0304, 0x0A0B_0C0D), (0x769E, vec![4, 3, 2, 1, 2, 0x0D, 0x0C, 0x0B, 0x0A]));
    assert_eq!(cmd::pet_follow(0x0102_0304), (0x769E, vec![4, 3, 2, 1, 9]));
}

#[test]
fn the_settings_and_their_limits() {
    assert_eq!(PetAttackSettings::from_profile(&json!({})), PetAttackSettings { on: false, recall: true, radius: 15, timeout: 3, resend: 5 });
    let s = PetAttackSettings::from_profile(&json!({"pet": {"attack": {"on": true, "recall": false, "radius": 100, "timeout": 0, "resend": 1}}}));
    assert_eq!(s, PetAttackSettings { on: true, recall: false, radius: 50, timeout: 1, resend: 3 });
    let mut p = json!({});
    let ok = |path: &str, v: serde_json::Value| profile_edit::apply_edits(&mut json!({}), &[(path.to_string(), v)]).is_ok();
    for (path, lo, hi) in [("pet.attack.radius", 3, 50), ("pet.attack.timeout", 1, 15), ("pet.attack.resend", 3, 30)] {
        assert!(ok(path, json!(lo)) && ok(path, json!(hi)), "{path}");
        assert!(!ok(path, json!(lo - 1)) && !ok(path, json!(hi + 1)), "{path}");
    }
    assert!(ok("pet.attack.on", json!(true)) && ok("pet.attack.recall", json!(false)));
    assert!(!ok("pet.attack.on", json!(1)));
    profile_edit::apply_edits(&mut p, &[("pet.attack.on".into(), json!(true)), ("pet.attack.radius".into(), json!(20))]).unwrap();
    assert_eq!(p["pet"]["attack"], json!({"on": true, "radius": 20}));
}

#[test]
fn off_by_default_and_without_a_pet_nothing_is_sent() {
    let (mut w, r, p) = setup(false);
    add_pet(&mut w, PET, 3, 1010.0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    for i in 0..12 {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, i * 1000))).is_empty());
    }
    // On, but no pet at all, then only the pickup pet (band 4).
    let (mut w, r, p) = setup(true);
    let mut bot = Bot::new(p, w.me.pos);
    assert!(orders(&bot.tick(&w, &r, None, t0)).is_empty());
    add_pet(&mut w, PICKUP, 4, 1010.0);
    for i in 1..8 {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, i * 1000))).is_empty());
    }
    // A dead or foreign attack pet is none either.
    w.pets.insert(PET, Pet { ref_id: WOLF, band: 3, hp: 0, dead: true, ..Default::default() });
    w.ents.insert(PET, cos(1010.0, ME));
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 10_000))).is_empty());
    w.pets.get_mut(&PET).unwrap().dead = false;
    w.pets.get_mut(&PET).unwrap().hp = 100;
    w.ents.get_mut(&PET).unwrap().owner_gid = Some(ME + 1);
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 12_000))).is_empty());
}

#[test]
fn a_new_target_is_given_to_the_pet_and_resent_on_the_interval() {
    let (mut w, r, p) = setup(true);
    add_pet(&mut w, PET, 3, 1010.0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert_eq!(orders(&bot.tick(&w, &r, None, t0)), vec![cmd::pet_attack(PET, A)]);
    assert!(bot.events.iter().any(|e| e.contains("pet: attacking Mangyang")), "{:?}", bot.events);
    // Not again before 5 s, once at 5 s, not again right after; the event line is not repeated.
    for t in [1000, 2000, 4900] {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, t))).is_empty(), "{t}");
    }
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 5000))), vec![cmd::pet_attack(PET, A)]);
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 5300))).is_empty());
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 10_100))), vec![cmd::pet_attack(PET, A)]);
    assert_eq!(bot.events.iter().filter(|e| e.contains("pet: attacking")).count(), 1);
    // A dies and B is next: the pet gets B at once.
    w.ents.get_mut(&A).unwrap().dead = true;
    w.ents.insert(B, monster(1060.0));
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 10_900))), vec![cmd::pet_attack(PET, B)]);
    // Nothing to fight: nothing is sent, and a pet near the character is left alone.
    w.ents.get_mut(&B).unwrap().dead = true;
    for i in 0..10 {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, 12_000 + i * 1000))).is_empty());
    }
}

#[test]
fn a_pet_that_shows_up_mid_fight_takes_the_current_target() {
    let (mut w, r, p) = setup(true);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert!(orders(&bot.tick(&w, &r, None, t0)).is_empty());
    add_pet(&mut w, PET, 3, 1010.0);
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 1000))), vec![cmd::pet_attack(PET, A)]);
}

#[test]
fn a_far_pet_is_called_back_first_then_the_order_follows() {
    let (mut w, r, p) = setup(true);
    add_pet(&mut w, PET, 3, 1400.0); // 40 m away, radius 15 m
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert_eq!(orders(&bot.tick(&w, &r, None, t0)), vec![cmd::pet_follow(PET)]);
    // Waiting (no order, no second call) until the pet is within the radius ...
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 1000))).is_empty());
    w.ents.get_mut(&PET).unwrap().pos = at(1050.0);
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 1800))), vec![cmd::pet_attack(PET, A)]);
}

#[test]
fn a_pet_that_does_not_come_gets_the_order_after_the_timeout() {
    let (mut w, r, mut p) = setup(true);
    p.pet_attack.timeout = 4;
    add_pet(&mut w, PET, 3, 1400.0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert_eq!(orders(&bot.tick(&w, &r, None, t0)), vec![cmd::pet_follow(PET)]);
    for t in [1000, 3900] {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, t))).is_empty(), "{t}");
    }
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 4000))), vec![cmd::pet_attack(PET, A)]);
    // The call is not repeated for the same target: only the resend, 5 s later.
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 8000))).is_empty());
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 9000))), vec![cmd::pet_attack(PET, A)]);
}

#[test]
fn without_recall_a_far_pet_is_ordered_at_once() {
    let (mut w, r, mut p) = setup(true);
    p.pet_attack.recall = false;
    add_pet(&mut w, PET, 3, 1400.0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert_eq!(orders(&bot.tick(&w, &r, None, t0)), vec![cmd::pet_attack(PET, A)]);
}

#[test]
fn between_targets_a_far_pet_is_called_back_every_five_seconds() {
    let (mut w, r, p) = setup(true);
    w.ents.get_mut(&A).unwrap().dead = true;
    add_pet(&mut w, PET, 3, 1400.0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert_eq!(orders(&bot.tick(&w, &r, None, t0)), vec![cmd::pet_follow(PET)]);
    for t in [1000, 4900] {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, t))).is_empty(), "{t}");
    }
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 5000))), vec![cmd::pet_follow(PET)]);
    w.ents.get_mut(&PET).unwrap().pos = at(1050.0);
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 10_000))).is_empty());
}

#[test]
fn no_orders_while_a_trip_owns_the_character() {
    let (mut w, r, p) = setup(true);
    add_pet(&mut w, PET, 3, 1010.0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    bot.mode = Mode::Town;
    for i in 0..8 {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, i * 1000))).is_empty());
    }
    bot.mode = Mode::Recalling { since: t0, resets: 0, revived: false };
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 9000))).is_empty());
    // Back to hunting: the target is new to the pet.
    bot.mode = Mode::Hunting;
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 10_000))), vec![cmd::pet_attack(PET, A)]);
    // Dead: nothing.
    w.me.dead = true;
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 20_000))).is_empty());
}

#[test]
fn the_call_back_is_only_before_the_first_order() {
    let (mut w, r, p) = setup(true);
    add_pet(&mut w, PET, 3, 1010.0);
    w.ents.insert(A, monster(1250.0)); // 25 m away
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert_eq!(orders(&bot.tick(&w, &r, None, t0)), vec![cmd::pet_attack(PET, A)]);
    // The pet runs to the monster, farther than the radius from the character: no follow, the resend on time.
    w.ents.get_mut(&PET).unwrap().pos = at(1240.0);
    for t in [1000, 2000, 4900] {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, t))).is_empty(), "{t}");
    }
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 5000))), vec![cmd::pet_attack(PET, A)]);
    assert!(!bot.events.iter().any(|e| e.contains("called back")), "{:?}", bot.events);
}

#[test]
fn the_pet_gets_whatever_monster_the_bot_fights() {
    let (mut w, r, p) = setup(true);
    add_pet(&mut w, PET, 3, 1400.0);
    w.ents.get_mut(&A).unwrap().attack_flags = 0;
    let mut bot = Bot::new(p, w.me.pos);
    // Not offered as a new target, but hitting the character: the bot fights it.
    w.combat.attackers.insert(A, Instant::now());
    let t0 = Instant::now();
    assert_eq!(orders(&bot.tick(&w, &r, None, t0)), vec![cmd::pet_follow(PET)]);
    w.ents.get_mut(&PET).unwrap().pos = at(1010.0);
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 1000))), vec![cmd::pet_attack(PET, A)]);
}

#[test]
fn a_pet_with_no_hp_left_is_no_attack_pet() {
    let (mut w, r, p) = setup(true);
    add_pet(&mut w, PET, 3, 1010.0);
    w.ents.get_mut(&PET).unwrap().hp = Some(0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    assert!(orders(&bot.tick(&w, &r, None, t0)).is_empty());
    w.ents.get_mut(&PET).unwrap().hp = Some(10);
    w.ents.get_mut(&PET).unwrap().dead = true;
    assert!(orders(&bot.tick(&w, &r, None, ms(t0, 1000))).is_empty());
    w.ents.get_mut(&PET).unwrap().dead = false;
    assert_eq!(orders(&bot.tick(&w, &r, None, ms(t0, 2000))), vec![cmd::pet_attack(PET, A)]);
}

#[test]
fn with_both_pets_only_the_attack_pet_is_ordered() {
    let (mut w, r, p) = setup(true);
    add_pet(&mut w, PICKUP, 4, 1005.0);
    add_pet(&mut w, PET, 3, 1010.0);
    let mut bot = Bot::new(p, w.me.pos);
    let t0 = Instant::now();
    let f = bot.tick(&w, &r, None, t0);
    assert_eq!(orders(&f), vec![cmd::pet_attack(PET, A)]);
    // A far pickup pet is not called back either.
    w.ents.get_mut(&PICKUP).unwrap().pos = at(1900.0);
    for i in 1..8 {
        assert!(orders(&bot.tick(&w, &r, None, ms(t0, i * 1000))).iter().all(|o| o.1[..4] == PET.to_le_bytes()));
    }
}

#[test]
fn no_orders_in_a_walk_storage_mode_leave_or_teleport() {
    let t0 = Instant::now();
    let cases: [(&str, fn(&mut Bot, &mut World)); 4] = [
        ("walk", |b, w| b.walk = Some(Walk::start(at(3000.0), &w.me.pos, "the spot", Instant::now()).unwrap())),
        ("storage", |b, _| b.profile.storage_on = true),
        ("leave", |b, _| b.leave = Some("test".into())),
        ("teleport", |_, w| w.combat.teleporting = true),
    ];
    for (name, set) in cases {
        let (mut w, r, p) = setup(true);
        add_pet(&mut w, PET, 3, 1010.0);
        let mut bot = Bot::new(p, w.me.pos);
        set(&mut bot, &mut w);
        for i in 0..4 {
            let f = bot.tick(&w, &r, None, ms(t0, i * 1000));
            assert!(orders(&f).is_empty(), "{name}: {f:?}");
        }
    }
}
