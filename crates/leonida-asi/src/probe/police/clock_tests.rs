use super::*;
use crate::anchors::ResolvedAnchors;
use leonida_core::PoliceHudState;
use leonida_db::PoliceTrack;
use std::path::PathBuf;

const WAVE: u32 = 0xda40_09f9;
const DURATION: u32 = 1859;
const GENERATION: u32 = 100;
const STRIDE: usize = 608;

extern "C" fn resolve_ped(ped: *const Entity) -> *mut c_void {
    ped.cast_mut().cast()
}

unsafe extern "C" fn wanted_level(ped: *mut c_void) -> i32 {
    (*ped.cast::<Entity>()).a as i32
}

fn put<const N: usize>(bytes: &mut [u8], offset: usize, value: [u8; N]) {
    bytes[offset..offset + N].copy_from_slice(&value);
}

fn cue(text: &str, start_sec: f32, end_sec: f32) -> SubtitleCue {
    SubtitleCue {
        source: text.into(),
        translated: text.into(),
        start_sec,
        end_sec,
        speaker: Some("Central/heli dispatch".into()),
    }
}

struct Rig {
    engine: LiveProbeEngine,
    db: SubtitleDatabase,
    cfg: LeonidaConfig,
    scanner: Vec<u8>,
    players: Vec<u8>,
    sounds: Vec<u8>,
    bucket: Vec<u8>,
    requests: Vec<u8>,
    active: Vec<u8>,
    _header: Vec<u8>,
}

impl Rig {
    fn new() -> Self {
        let mut db = SubtitleDatabase::default();
        db.police.loaded = true;
        let mut scanner = vec![0; 0x5600];
        let mut active = vec![0; 2 * 0x2c0];
        let mut players = vec![0; 2 * 0xa48];
        let mut sounds = vec![0; 2 * STRIDE];
        let mut requests = vec![0; 2 * 12];
        let mut bucket = vec![0; 0x8ad0];
        let mut header = vec![0; 32];
        put(&mut header, 0, (bucket.as_ptr() as usize).to_le_bytes());
        put(&mut header, 8, (STRIDE as u32).to_le_bytes());
        put(&mut header, 12, 12u32.to_le_bytes());
        put(&mut header, 16, 1u32.to_le_bytes());
        put(&mut bucket, 0x8aa8, 2u16.to_le_bytes());
        put(&mut bucket, 0x8aae, 2u16.to_le_bytes());
        put(
            &mut bucket,
            0x8ab8,
            (sounds.as_ptr() as usize).to_le_bytes(),
        );
        put(
            &mut bucket,
            0x8ac0,
            (requests.as_ptr() as usize).to_le_bytes(),
        );
        let scanner_base = scanner.as_ptr() as usize;
        for (i, (text, place)) in [("First", "Pier"), ("Other", "Airport")]
            .into_iter()
            .enumerate()
        {
            let wave = WAVE + i as u32;
            db.police.by_stream_id.insert(wave & 0x1fff_ffff, i);
            db.police.tracks.push(PoliceTrack {
                n: i as i64,
                id: text.into(),
                title: text.into(),
                duration_sec: 1.859,
                cues: vec![cue(text, 0.0, 1.859)],
                ui_annotation: Some(format!(r#"{{"location":"{place}"}}"#)),
            });
            let voice = i * 0x2c0;
            let player = i * 0xa48;
            let slot = i * STRIDE;
            let entry = 0x1000 + i * 8;
            put(
                &mut scanner,
                entry,
                (active.as_ptr() as usize + voice).to_le_bytes(),
            );
            put(
                &mut active,
                voice + 0x1c8,
                (players.as_ptr() as usize + player).to_le_bytes(),
            );
            put(&mut active, voice + 0x214, 5u32.to_le_bytes());
            put(&mut players, player + 0xa38, wave.to_le_bytes());
            put(&mut players, player + 0x1c8, GENERATION.to_le_bytes());
            put(&mut players, player + 0x1cc, (i as u16).to_le_bytes());
            put(&mut bucket, 0x6208 + 4 * i, GENERATION.to_le_bytes());
            put(&mut sounds, slot, 0x65f93a0usize.to_le_bytes());
            sounds[slot + 0xfe] = 0x1a;
            put(&mut sounds, slot + 0x118, DURATION.to_le_bytes());
            put(&mut sounds, slot + 0x128, (i as u16).to_le_bytes());
            put(&mut requests, i * 12, wave.to_le_bytes());
        }
        put(&mut scanner, 0x258, (scanner_base + 0x1000).to_le_bytes());
        put(&mut scanner, 0x260, 1u16.to_le_bytes());
        put(&mut scanner, 0x262, 2u16.to_le_bytes());
        let anchors = ResolvedAnchors {
            g_police_scanner: Some(scanner_base),
            fn_resolve_ped_handle: Some(resolve_ped as *const () as usize),
            fn_get_ped_wanted_level: Some(wanted_level as *const () as usize),
            g_sound_pool_buckets_slot: Some(header.as_ptr() as usize),
            g_sound_slot_stride: Some(header.as_ptr() as usize + 8),
            vt_speech_sound: Some(0x65f93a0),
            ..Default::default()
        };
        Self {
            engine: LiveProbeEngine::new(anchors, PathBuf::new()),
            db,
            cfg: {
                let mut cfg = LeonidaConfig::default();
                cfg.police.caption_hold_sec = 0.0;
                cfg
            },
            scanner,
            players,
            sounds,
            bucket,
            requests,
            active,
            _header: header,
        }
    }

    fn tick(&mut self, wanted: u64, ms: u32, delta: f32) -> PoliceHudState {
        put(&mut self.sounds, 0x114, ms.to_le_bytes());
        let mut snap = HudSnapshot::default();
        self.engine.poll_police_scanner(
            Ped { a: wanted, b: 1 },
            Some(&self.db),
            &self.cfg,
            &mut snap,
            delta,
            false,
        );
        snap.police
    }
}

#[test]
fn ambient_dispatch_cannot_enter_a_new_pursuit() {
    let mut r = Rig::new();
    for (stars, elapsed) in [(0, 0), (0, 54), (0, 310), (1, 530)] {
        let state = r.tick(stars, elapsed, 0.08);
        assert!(!state.visible && !state.caption_visible);
        assert!(state.caption_source.is_empty() && !state.has_dispatch_facts());
    }
}

#[test]
fn clearing_stars_keeps_the_playing_call_but_immediately_drops_the_board() {
    let mut r = Rig::new();
    let active = r.tick(2, 100, 0.08);
    assert!(active.caption_visible && active.has_dispatch_facts());
    for elapsed in [180, 410] {
        let tail = r.tick(0, elapsed, 0.08);
        assert_eq!(tail.caption_source, "First");
        assert!(tail.caption_visible && !tail.has_dispatch_facts());
        assert_eq!(tail.card_alpha, 0.0);
    }
    assert!(!r.tick(0, DURATION, 0.08).visible);
}

#[test]
fn speech_queued_at_zero_stars_can_start_during_a_pursuit() {
    let mut r = Rig::new();
    assert!(!r.tick(0, 0, 0.08).visible);
    let state = r.tick(1, 54, 0.08);
    assert_eq!(state.caption_source, "First");
    assert_eq!(state.location_text.as_deref(), Some("Pier"));
}

#[test]
fn opted_in_ambient_call_waits_for_playback_after_clear() {
    let mut r = Rig::new();
    r.cfg.police.show_ambient_captions = true;
    for elapsed in [0, u32::MAX, 0] {
        let snap = r.tick(2, elapsed, 2.5);
        assert!(!snap.visible && snap.location_text.is_none());
    }
    assert!(!r.tick(0, 0, 0.08).visible);
    let live = r.tick(0, 30, 0.08);
    assert_eq!(live.caption_source, "First");
    assert!(live.location_text.is_none());
    assert!(!r.tick(0, DURATION, 0.08).caption_visible);
}

#[test]
fn stalled_audio_holds_only_the_current_cue_and_never_refreshes_facts() {
    let mut r = Rig::new();
    r.cfg.police.keep_intel_until_clear = false;
    r.cfg.police.fact_expire_sec = 1.0;
    let live = r.tick(2, 150, 0.08);
    assert_eq!(live.caption_source, "First");
    assert_eq!(live.location_text.as_deref(), Some("Pier"));
    let stalled = r.tick(2, 150, 5.3);
    assert!(stalled.caption_visible && stalled.location_text.is_none());
    assert!(!r.tick(2, DURATION, 0.02).caption_visible);
}

#[test]
fn joining_and_seeking_use_sound_time_including_gaps_and_short_cues() {
    let mut r = Rig::new();
    r.db.police.tracks[0].cues = vec![
        cue("One", 0.0, 0.25),
        cue("Two", 0.45, 0.94),
        cue("Three", 1.2, 1.7),
    ];
    assert_eq!(r.tick(2, 520, 4.0).caption_source, "Two");
    assert!(!r.tick(2, 1120, 0.02).caption_visible);
    assert_eq!(r.tick(2, 1300, 0.02).caption_source, "Three");
    assert!(!r.tick(2, 1800, 0.02).caption_visible);
    let mut short = Rig::new();
    short.cfg.police.show_ambient_captions = true;
    put(&mut short.sounds, 0x118, 45u32.to_le_bytes());
    assert!(short.tick(0, 1, 0.08).caption_visible);
    assert!(!short.tick(0, 45, 0.01).caption_visible);
}

#[test]
fn stale_generation_waits_and_an_intermittent_read_does_not_reapply_facts() {
    let mut r = Rig::new();
    r.cfg.police.keep_intel_until_clear = false;
    r.cfg.police.fact_expire_sec = 1.0;
    put(&mut r.bucket, 0x6208, (GENERATION - 1).to_le_bytes());
    assert!(!r.tick(2, 640, 0.08).visible);
    put(&mut r.bucket, 0x6208, GENERATION.to_le_bytes());
    assert_eq!(r.tick(2, 720, 0.08).location_text.as_deref(), Some("Pier"));
    r.sounds[0xfe] = 0;
    assert!(r.tick(2, 820, 0.10).caption_visible);
    r.sounds[0xfe] = 0x1a;
    let resumed = r.tick(2, 830, 0.94);
    assert!(resumed.caption_visible && resumed.location_text.is_none());
}

#[test]
fn an_audible_second_source_wins_over_a_queued_or_finished_first() {
    let mut r = Rig::new();
    put(&mut r.scanner, 0x260, 2u16.to_le_bytes());
    put(&mut r.sounds, STRIDE + 0x114, 126u32.to_le_bytes());
    let live = r.tick(2, 0, 0.08);
    assert_eq!(live.caption_source, "Other");
    assert_eq!(live.location_text.as_deref(), Some("Airport"));
    assert_eq!(r.tick(2, DURATION, 0.08).caption_source, "Other");
}

#[test]
fn valid_secondary_handle_reuse_is_a_new_call_even_when_the_primary_is_unchanged() {
    let mut r = Rig::new();
    r.cfg.police.show_ambient_captions = true;
    put(&mut r.players, 0x1c8, 0u64.to_le_bytes());
    put(&mut r.players, 8, GENERATION.to_le_bytes());
    assert!(r.tick(2, 820, 0.08).caption_visible);
    assert!(r.tick(0, 960, 0.08).caption_visible);
    put(&mut r.players, 8, (GENERATION + 1).to_le_bytes());
    put(&mut r.bucket, 0x6208, (GENERATION + 1).to_le_bytes());
    assert!(r.tick(0, 50, 0.08).caption_visible);
}

#[test]
fn invalid_wanted_read_is_not_a_clear_or_a_new_pursuit() {
    let mut r = Rig::new();
    assert_eq!(r.tick(2, 80, 0.08).wanted_level, 2);
    for invalid in [u64::MAX, 13] {
        let snap = r.tick(invalid, 180, 0.08);
        assert_eq!(snap.wanted_level, 2);
        assert_eq!(snap.location_text.as_deref(), Some("Pier"));
        assert!(snap.caption_visible);
    }
    let cleared = r.tick(0, 240, 0.08);
    assert!(cleared.caption_visible && !cleared.has_dispatch_facts());
}

#[test]
fn a_recycled_active_slot_drops_the_old_caption_before_the_new_call_starts() {
    let mut r = Rig::new();
    assert_eq!(r.tick(2, 160, 0.08).caption_source, "First");
    put(&mut r.players, 0xa38, (WAVE + 1).to_le_bytes());
    put(&mut r.requests, 0, (WAVE + 1).to_le_bytes());
    put(&mut r.players, 0x1c8, (GENERATION + 1).to_le_bytes());
    put(&mut r.bucket, 0x6208, (GENERATION + 1).to_le_bytes());
    let waiting = r.tick(2, 0, 0.08);
    assert!(!waiting.caption_visible);
    assert_eq!(waiting.location_text.as_deref(), Some("Pier"));
    assert_eq!(r.tick(2, 70, 0.08).caption_source, "Other");
}

#[test]
fn cue_end_bounds_a_clock_without_sound_or_track_duration() {
    let mut r = Rig::new();
    r.cfg.police.show_ambient_captions = true;
    put(&mut r.sounds, 0x118, u32::MAX.to_le_bytes());
    r.db.police.tracks[0].duration_sec = 0.0;
    assert_eq!(r.tick(0, 140, 0.08).caption_source, "First");
    assert!(!r.tick(0, DURATION, 0.08).caption_visible);
}

#[test]
fn a_moving_auxiliary_voice_takes_over_from_a_stationary_scanner() {
    let mut r = Rig::new();
    let second = r.scanner.as_ptr() as usize + 0x1008;
    put(&mut r.scanner, 0x55d0, second.to_le_bytes());
    put(&mut r.scanner, 0x55d8, 1u16.to_le_bytes());
    put(&mut r.scanner, 0x55da, 1u16.to_le_bytes());
    assert_eq!(r.tick(2, 150, 0.08).caption_source, "First");
    put(&mut r.sounds, STRIDE + 0x114, 70u32.to_le_bytes());
    assert_eq!(r.tick(2, 150, 0.08).caption_source, "Other");
    put(&mut r.sounds, STRIDE + 0x114, 140u32.to_le_bytes());
    assert_eq!(r.tick(2, 150, 0.08).caption_source, "Other");
    put(&mut r.sounds, STRIDE + 0x114, DURATION.to_le_bytes());
    assert!(!r.tick(2, 150, 0.08).caption_visible);
    assert_eq!(r.tick(2, 240, 0.08).caption_source, "First");
}

#[test]
fn a_short_single_cue_does_not_fill_the_silent_tail() {
    let mut r = Rig::new();
    r.db.police.tracks[0].cues[0].end_sec = 0.52;
    assert!(r.tick(2, 310, 0.08).caption_visible);
    assert!(!r.tick(2, 520, 0.08).caption_visible);
    assert!(!r.tick(2, 1800, 0.08).caption_visible);
}

#[test]
fn one_voice_appearing_through_two_wrappers_never_replays_its_report() {
    let mut r = Rig::new();
    r.cfg.police.keep_intel_until_clear = false;
    r.cfg.police.fact_expire_sec = 1.0;
    put(&mut r.players, 0xa48 + 0xa38, WAVE.to_le_bytes());
    put(
        &mut r.players,
        0xa48 + 0x1c8,
        u64::from(GENERATION).to_le_bytes(),
    );
    put(&mut r.scanner, 0x260, 2u16.to_le_bytes());
    let first = r.tick(2, 50, 0.08);
    assert_eq!(first.location_text.as_deref(), Some("Pier"));
    assert_eq!(r.engine.police_playback.active.len(), 1);
    put(&mut r.scanner, 0x260, 1u16.to_le_bytes());
    put(
        &mut r.scanner,
        0x1000,
        (r.active.as_ptr() as usize + 0x2c0).to_le_bytes(),
    );
    let second = r.tick(2, 470, 1.2);
    assert!(second.caption_visible);
    assert!(second.location_text.is_none());
}

fn secondary(r: &mut Rig, offset: usize, ms: u32) {
    let handle = (1u64 << 32) | u64::from(GENERATION);
    put(&mut r.players, offset, handle.to_le_bytes());
    put(&mut r.requests, 12, WAVE.to_le_bytes());
    put(&mut r.sounds, STRIDE + 0x114, ms.to_le_bytes());
}

#[test]
fn a_live_matching_secondary_can_play_past_a_queued_finished_or_unrelated_primary() {
    for offset in [8, 16] {
        for (ms, request) in [(0, WAVE), (DURATION, WAVE), (350, WAVE + 1)] {
            let mut r = Rig::new();
            secondary(&mut r, offset, 230);
            put(&mut r.requests, 0, request.to_le_bytes());
            assert_eq!(r.tick(2, ms, 0.08).caption_source, "First");
            assert_eq!(
                r.engine
                    .police_playback
                    .active
                    .values()
                    .next()
                    .unwrap()
                    .elapsed_sec,
                Some(0.23)
            );
        }
    }
}

#[test]
fn losing_a_wrapper_at_the_end_of_a_live_sound_never_reissues_its_report() {
    let mut r = Rig::new();
    r.tick(2, DURATION - 40, 0.08);
    r.engine
        .police_fsm
        .apply_annotation(r#"{"clear":true}"#, None, None, 0.0);
    put(&mut r.scanner, 0x260, 0u16.to_le_bytes());
    assert!(!r.tick(2, DURATION - 35, 0.08).caption_visible);
    put(&mut r.scanner, 0x260, 1u16.to_le_bytes());
    let resumed = r.tick(2, DURATION - 30, 0.08);
    assert!(resumed.caption_visible && resumed.location_text.is_none());
    put(&mut r.scanner, 0x260, 0u16.to_le_bytes());
    put(&mut r.bucket, 0x6208, (GENERATION + 1).to_le_bytes());
    r.tick(2, DURATION, 0.08);
    assert!(r.engine.police_playback.active.is_empty());
}

#[test]
fn invalid_secondary_cannot_start_a_waiting_primary() {
    for ms in [0, DURATION, DURATION + 10, u32::MAX] {
        let mut r = Rig::new();
        secondary(&mut r, 8, ms);
        assert!(!r.tick(2, 0, 0.08).caption_visible);
    }
    let mut r = Rig::new();
    secondary(&mut r, 8, 230);
    for request in [0, WAVE + 1, u32::MAX] {
        put(&mut r.requests, 12, request.to_le_bytes());
        assert!(!r.tick(2, 0, 0.08).caption_visible);
    }
    put(&mut r.requests, 12, WAVE.to_le_bytes());
    put(&mut r.bucket, 0x620c, (GENERATION - 1).to_le_bytes());
    assert!(!r.tick(2, 0, 0.08).caption_visible);
}

#[test]
fn a_secondary_keeps_its_consumed_report_across_a_transient_read_and_primary_overlap() {
    let mut r = Rig::new();
    secondary(&mut r, 8, 230);
    assert_eq!(r.tick(2, 0, 0.08).location_text.as_deref(), Some("Pier"));
    r.engine
        .police_fsm
        .apply_annotation(r#"{"clear":true}"#, None, None, 0.0);
    put(&mut r.bucket, 0x620c, (GENERATION - 1).to_le_bytes());
    assert!(r.tick(2, 0, 0.08).caption_visible);
    put(&mut r.bucket, 0x620c, GENERATION.to_le_bytes());
    secondary(&mut r, 8, 400);
    assert!(r.tick(2, 0, 0.08).location_text.is_none());
    secondary(&mut r, 8, 480);
    assert!(r.tick(2, 100, 0.08).location_text.is_none());
}

#[test]
fn a_conflicting_or_missing_request_cannot_steal_a_live_sound_or_replay_a_report() {
    for missing in [false, true] {
        for cleared in [false, true] {
            let mut r = Rig::new();
            assert_eq!(r.tick(2, 100, 0.08).location_text.as_deref(), Some("Pier"));
            if cleared {
                assert!(r.tick(0, 130, 0.08).caption_visible);
            } else {
                r.engine
                    .police_fsm
                    .apply_annotation(r#"{"clear":true}"#, None, None, 0.0);
            }
            if missing {
                put(&mut r.sounds, 0x128, 2u16.to_le_bytes());
            }
            put(&mut r.players, 0xa38, (WAVE + 1).to_le_bytes());
            let uncertain = r.tick(2, 170, 0.08);
            assert_ne!(uncertain.caption_source, "Other");
            assert!(uncertain.location_text.is_none());
            put(&mut r.players, 0xa38, WAVE.to_le_bytes());
            put(&mut r.sounds, 0x128, 0u16.to_le_bytes());
            let resumed = r.tick(2, 240, 0.08);
            assert!(resumed.location_text.is_none());
            assert_eq!(resumed.caption_visible, !cleared);
        }
    }
}
