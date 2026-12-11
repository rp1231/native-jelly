use super::native_seek_pump_tests::Rig;
use super::*;
use crate::player::ffi_host;
use crate::player::shared::PlaybackState;
use std::os::raw::c_int;

struct ProgressiveGuard(#[allow(dead_code)] nj_base::testlock::Serial);

impl Drop for ProgressiveGuard {
    fn drop(&mut self) {
        ffi_host::hush_ticker_for_test(false);
        ffi_host::refuse_feed_lane_for_test(None);
        super::super::set_vclock_for_test(None);
        CLOCK_WATCH_SINCE_MS.store(0, Relaxed);
    }
}

fn setup_progressive_rig() -> (Rig, ProgressiveGuard) {
    let lock = nj_base::testlock::serial();
    let mut rig = Rig::new(None);
    ffi_host::hush_ticker_for_test(true);
    super::super::set_vclock_for_test(Some(1_000));
    ffi_host::clock_run_for_test(0);
    SHARED.frames.store(2, Relaxed);
    rig.eng().max_fed_video_pts = 1_000_000_000;
    rig.eng().max_fed_audio_pts = 1_000_000_000;
    // The engine starts inside its startup prime, which owns the clock (no sample may be judged
    // under it); one frame plays it out, so every test begins on a running clock.
    rig.frame();
    assert!(!rig.eng().prime_play, "PRECONDITION: the startup prime has released the clock");
    (rig, ProgressiveGuard(lock))
}

fn emit_pos(rig: &mut Rig, pts_ns: i64) {
    let epoch = rig.eng().native_epoch;
    super::super::sf_on_event(epoch, 0, pts_ns, std::ptr::null());
}

#[test]
fn slow_motion_progressive_original_pauses_and_shows_buffering() {
    let (mut rig, _guard) = setup_progressive_rig();

    // Baseline frame so CLOCK_WATCH_SINCE_MS is initialized at t=1000ms.
    super::super::set_vclock_for_test(Some(1_000));
    emit_pos(&mut rig, 1_000_000_000);
    rig.frame();
    assert!(ffi_host::clock_state_for_test().1);

    // 0.5x slow-motion: 200ms wall -> 100ms media (+90ms debt/tick -> trips on 2nd tick).
    super::super::set_vclock_for_test(Some(1_200));
    emit_pos(&mut rig, 1_100_000_000);
    rig.frame();
    assert!(ffi_host::clock_state_for_test().1, "90ms < 100ms threshold");

    super::super::set_vclock_for_test(Some(1_400));
    emit_pos(&mut rig, 1_200_000_000);
    rig.frame();

    assert!(!ffi_host::clock_state_for_test().1, "Starfish should be paused");
    assert!(SHARED.hls_rebuffering.load(Acquire));
    assert_eq!(crate::player::state(&rig.ps), PlaybackState::Buffering);
    assert!(rig.eng().prime_play);
}

#[test]
fn dead_link_progressive_original_pauses_when_native_clock_stops() {
    let (mut rig, _guard) = setup_progressive_rig();

    super::super::set_vclock_for_test(Some(1_000));
    emit_pos(&mut rig, 1_000_000_000);
    // 200ms reserve ahead of presented position.
    rig.eng().max_fed_video_pts = 1_200_000_000;
    rig.eng().max_fed_audio_pts = 1_200_000_000;
    rig.frame();
    assert!(ffi_host::clock_state_for_test().1);

    // Silence >= NATIVE_CLOCK_STOPPED_MS (1005ms) outlasts the 200ms reserve.
    super::super::set_vclock_for_test(Some(1_000 + NATIVE_CLOCK_STOPPED_MS));
    rig.frame();

    assert!(!ffi_host::clock_state_for_test().1, "Starfish should be paused on dead link");
    assert!(SHARED.hls_rebuffering.load(Acquire));
    assert_eq!(crate::player::state(&rig.ps), PlaybackState::Buffering);
    assert!(rig.eng().prime_play);
}

#[test]
fn auto_original_watch_is_unheld_by_progressive_rebuffer() {
    let (mut rig, _guard) = setup_progressive_rig();
    crate::route::mark_auto_original_watched_for_test(&mut rig.ps, true);

    super::super::set_vclock_for_test(Some(1_000));
    emit_pos(&mut rig, 1_000_000_000);
    rig.frame();

    super::super::set_vclock_for_test(Some(1_200));
    emit_pos(&mut rig, 1_100_000_000);
    super::super::set_vclock_for_test(Some(1_400));
    emit_pos(&mut rig, 1_200_000_000);
    rig.frame();

    assert!(ffi_host::clock_state_for_test().1, "Auto Original supervisor must not be held");
    assert!(!SHARED.hls_rebuffering.load(Acquire));
}

#[test]
fn progressive_rebuffer_releases_when_video_queue_reaches_cap() {
    let (mut rig, _guard) = setup_progressive_rig();

    super::super::set_vclock_for_test(Some(1_000));
    emit_pos(&mut rig, 1_000_000_000);
    rig.frame();
    super::super::set_vclock_for_test(Some(1_200));
    emit_pos(&mut rig, 1_100_000_000);
    super::super::set_vclock_for_test(Some(1_400));
    emit_pos(&mut rig, 1_200_000_000);
    rig.frame();
    assert!(!ffi_host::clock_state_for_test().1, "PRECONDITION: the hold paused the sink");

    let plays_before = ffi_host::play_calls_for_test();

    // The link recovers, and the device's two buffers fill in order. A hold lifts the feed-ahead
    // throttle, so the only thing that stops the video lane is the pipeline's own BufferFull: the
    // sink took 200 ms past the presented frame (short of the 700 ms decoder prime, as a
    // high-bitrate file's native buffer can be) and refuses the rest, and the demuxer then fills the
    // application queue to its byte cap. Neither buffer can grow now, so the hold must release
    // rather than wait for a decoder depth that can no longer arrive.
    rig.eng().max_fed_video_pts = 1_400_000_000;
    rig.eng().max_fed_audio_pts = 1_400_000_000;
    ffi_host::refuse_feed_lane_for_test(Some(1));
    let qv = crate::aq::queue_ptr(rig.eng().aq_video.as_ref());
    let cap = crate::aq::aq_cap(qv);
    let big_au = vec![0u8; 1024 * 1024];
    let mut pts = 1_400_000_000i64;
    // Two rounds: the first frame takes the queue's head AU into the lane's pending slot (the
    // refused AU waits there, out of the queue), and the parked demuxer tops the queue up behind it.
    for _ in 0..2 {
        while crate::aq::aq_bytes(qv) < cap {
            crate::aq::aq_push(qv, big_au.as_ptr(), big_au.len() as c_int, pts, 0, 1);
            pts += 40_000_000;
        }
        rig.frame();
    }

    assert_eq!(ffi_host::play_calls_for_test(), plays_before + 1);
    assert!(ffi_host::clock_state_for_test().1, "Starfish should resume Play");
    assert!(!SHARED.hls_rebuffering.load(Acquire));
    assert!(!rig.eng().prime_play);
}

#[test]
fn progressive_rebuffer_releases_on_aq_producer_done_even_below_prime_ns() {
    let (mut rig, _guard) = setup_progressive_rig();

    super::super::set_vclock_for_test(Some(1_000));
    emit_pos(&mut rig, 1_000_000_000);
    rig.frame();
    super::super::set_vclock_for_test(Some(1_200));
    emit_pos(&mut rig, 1_100_000_000);
    super::super::set_vclock_for_test(Some(1_400));
    emit_pos(&mut rig, 1_200_000_000);
    rig.frame();
    assert!(!ffi_host::clock_state_for_test().1);

    let plays_before = ffi_host::play_calls_for_test();
    let qv = crate::aq::queue_ptr(rig.eng().aq_video.as_ref());
    let au = [0u8; 64];
    crate::aq::aq_push(qv, au.as_ptr(), au.len() as c_int, 1_300_000_000, 1, 1);
    crate::aq::aq_set_eof(qv);

    rig.frame();

    assert_eq!(ffi_host::play_calls_for_test(), plays_before + 1);
    assert!(ffi_host::clock_state_for_test().1, "EOF releases hold even below PRIME_NS");
    assert!(!SHARED.hls_rebuffering.load(Acquire));
    assert!(!rig.eng().prime_play);
}

/// Slow motion trips the clock debt: the hold the other cases start from.
fn hold_on_debt(rig: &mut Rig) {
    super::super::set_vclock_for_test(Some(1_000));
    emit_pos(rig, 1_000_000_000);
    rig.frame();
    super::super::set_vclock_for_test(Some(1_200));
    emit_pos(rig, 1_100_000_000);
    super::super::set_vclock_for_test(Some(1_400));
    emit_pos(rig, 1_200_000_000);
    rig.frame();
    assert!(!ffi_host::clock_state_for_test().1, "PRECONDITION: the hold paused the sink");
    assert!(SHARED.hls_rebuffering.load(Acquire), "PRECONDITION: the hold reads Buffering");
}

/// The viewer pauses inside a progressive hold. The hold's own release (here the end of the stream)
/// must not start the clock over the viewer's Pause; the viewer's later Play resumes, once.
#[test]
fn a_viewer_pause_inside_a_progressive_hold_outranks_its_release() {
    let (mut rig, _guard) = setup_progressive_rig();
    hold_on_debt(&mut rig);
    let plays_before = ffi_host::play_calls_for_test();

    assert!(crate::player::lifecycle::set_transport_paused(&mut rig.pa, true), "the Pause is accepted");
    assert!(TX.paused.load(Relaxed));

    let qv = crate::aq::queue_ptr(rig.eng().aq_video.as_ref());
    let au = [0u8; 64];
    crate::aq::aq_push(qv, au.as_ptr(), au.len() as c_int, 1_300_000_000, 1, 1);
    crate::aq::aq_set_eof(qv);
    for _ in 0..5 {
        rig.frame();
    }
    assert_eq!(ffi_host::play_calls_for_test(), plays_before, "the release played over the viewer's Pause");
    assert!(!ffi_host::clock_state_for_test().1, "the sink stays paused for the viewer");

    assert!(crate::player::lifecycle::set_transport_paused(&mut rig.pa, false), "the Play is accepted");
    for _ in 0..5 {
        rig.frame();
    }
    assert_eq!(ffi_host::play_calls_for_test(), plays_before + 1, "the viewer's Play resumes, once");
    assert!(ffi_host::clock_state_for_test().1);
    assert!(!SHARED.hls_rebuffering.load(Acquire));
    assert!(!rig.eng().prime_play);
}

/// A seek inside a progressive hold takes the clock from it at once: a seek that waited for the
/// hold would wait as long as the link stays dead. The hold must not later Play over the seek; the
/// seek's own prime starts the clock at the landed keyframe, once, and the Buffering readout goes.
#[test]
fn a_seek_inside_a_progressive_hold_takes_the_clock_from_it() {
    let (mut rig, _guard) = setup_progressive_rig();
    hold_on_debt(&mut rig);
    let plays_before = ffi_host::play_calls_for_test();
    const TARGET: i64 = super::native_seek_pump_tests::TARGET_NS;

    // `arm` frames until the pump has flushed for the seek, and panics if it never does.
    rig.arm(TARGET);
    assert!(!SHARED.hls_rebuffering.load(Acquire), "Seeking, not the hold, owns the readout");
    assert_eq!(ffi_host::play_calls_for_test(), plays_before, "the hold did not Play over the seek");

    rig.land_keyframe_with_key(TARGET, 60, crate::aq::AU_KEY);
    let qa = crate::aq::queue_ptr(rig.eng().aq_audio.as_ref());
    let au = [0u8; 64];
    for i in 0..100 {
        crate::aq::aq_push(qa, au.as_ptr(), au.len() as c_int, TARGET + i * 32_000_000, 1, 2);
    }
    for _ in 0..60 {
        rig.frame();
        if !rig.eng().prime_play {
            break;
        }
    }
    assert!(!rig.eng().prime_play, "the seek's prime Played");
    assert_eq!(ffi_host::play_calls_for_test(), plays_before + 1, "one Play: the seek's");
    assert_eq!(ffi_host::seek_log_for_test(), vec![TARGET / 1_000_000], "the seek landed natively");
    assert!(ffi_host::clock_state_for_test().1, "playback continues after the landing");
    assert!(!SHARED.hls_rebuffering.load(Acquire));
}
