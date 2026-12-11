//! Strict original-stream override and ordinary disabled-direct-play routing.
use super::*;
use super::test_support::*;

#[test]
fn direct_play_modes_compose_with_each_quality_ceiling() {
    for q in QUALITY_LADDER {
        for measured in [(0, 0, 0), (3_000, 1280, 720), (60_000, 3840, 2160)] {
            let ordinary = quality_policy(q, false, measured.0, measured.1, measured.2);
            let auto = direct_play_policy(DirectPlayMode::Auto, ordinary);
            assert_eq!((auto.direct_play, auto.remux), (ordinary.direct_play, ordinary.remux));
            let disabled = direct_play_policy(DirectPlayMode::Disabled, ordinary);
            assert!(!disabled.direct_play);
            assert_eq!(disabled.remux, ordinary.remux);
            let forced = direct_play_policy(DirectPlayMode::Forced, ordinary);
            assert!(forced.direct_play && !forced.remux);
        }
    }
}

const HEVC_EAC3: &str = r#"{"Type":"Video","Codec":"hevc","Index":0},{"Type":"Audio","Codec":"eac3","Index":1,"Channels":6}"#;

/// One resolve of the loopback item under `configure`; the plan and what the server saw.
#[cfg(feature = "devtriggers")]
fn resolve_jf(info: String, configure: impl FnOnce(&mut ResolveEnv)) -> (Plan, Vec<JfRequest>) {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    resolve_jf_locked(&ps, info, configure)
}

/// [`resolve_jf`] for a test that already holds the registry guard.
#[cfg(feature = "devtriggers")]
fn resolve_jf_locked(ps: &PlaybackSession, info: String, configure: impl FnOnce(&mut ResolveEnv)) -> (Plan, Vec<JfRequest>) {
    assert!(nj_net::net::global_init());
    let lb = JfLoopback::start(info, user_config(None, true, None, "Default"));
    let rk = jf_rk();
    let mut env = ResolveEnv::snapshot(ps, crate::stores::metadata::MetadataStore::default().view(), lb.sid, &rk);
    let mut track = eac3_track();
    track.id = 2;
    let mut item = fourk_item(lb.sid, vec![track]);
    item.rk = rk.clone();
    env.cached_item = Some(item);
    configure(&mut env);
    let part = format!("/Videos/{JF_GUID}/stream.mkv?static=true&MediaSourceId={JF_GUID}");
    let plan = build_stream(&rk, &part, "hevc", "eac3", &env);
    (plan, lb.finish())
}

#[test]
#[cfg(feature = "devtriggers")]
fn force_registers_original_despite_saved_quality_relay_and_device_raster() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    restore_quality(Quality::P480);
    restore_direct_play_mode(DirectPlayMode::Forced);
    let (plan, requests) = resolve_jf_locked(&ps, playback_info(true, "mkv", HEVC_EAC3, None), |env| {
        crate::catalog::client_for(env.sid).unwrap().set_link(crate::catalog::probe::Location::Relay);
        if let Some(item) = env.cached_item.as_mut() {
            item.width = 7680;
            item.height = 4320;
        }
    });
    assert!(plan.url.contains(&format!("/Videos/{JF_GUID}/stream.mkv?static=true")), "{}", plan.url);
    assert!(plan.tsession.is_empty() && plan.contract.ceiling.is_none() && !plan.contract.remux);
    assert!(plan.auto_original.is_none() && !plan.auto_original_watched);
    assert_eq!(plan.direct_play_mode, DirectPlayMode::Forced);
    let body = playback_info_body(&requests);
    assert_eq!(body["EnableDirectPlay"], true);
    assert_eq!(body["AllowVideoStreamCopy"], false);
    assert_eq!(body["MaxStreamingBitrate"].as_i64(), Some(200_000_000), "Force asks for the original, unbounded");
    assert_eq!(quality(), Quality::P480, "Force must retain the saved ceiling");
    restore_quality(Quality::Original);
    restore_direct_play_mode(DirectPlayMode::Auto);
}

#[test]
#[cfg(feature = "devtriggers")]
fn force_server_refusal_or_a_conversion_answer_never_plays_a_conversion() {
    let url = format!("/videos/{JF_GUID}/master.m3u8?VideoCodec=h264&AudioCodec=aac&TranscodeReasons=VideoCodecNotSupported");
    for info in [
        playback_info(false, "mkv", HEVC_EAC3, Some(&url)),
        r#"{"MediaSources":[],"ErrorCode":"NotAllowed"}"#.to_string(),
    ] {
        let (plan, requests) = resolve_jf(info, |env| env.direct_play_mode = DirectPlayMode::Forced);
        assert!(plan.url.is_empty() && plan.tsession.is_empty());
        assert!(plan.verdict.as_ref().unwrap().text().contains("Force Direct Play is on"));
        assert_eq!(requests.iter().filter(|r| r.line.contains("/PlaybackInfo")).count(), 1);
    }
}

#[test]
#[cfg(feature = "devtriggers")]
fn disabling_direct_play_keeps_codec_preserving_remux() {
    let url = format!("/videos/{JF_GUID}/stream.mkv?VideoCodec=hevc&AudioCodec=eac3&TranscodeReasons=ContainerNotSupported");
    let (plan, requests) = resolve_jf(playback_info(false, "mkv", HEVC_EAC3, Some(&url)), |env| {
        env.direct_play_mode = DirectPlayMode::Disabled;
    });
    let body = playback_info_body(&requests);
    assert_eq!(body["EnableDirectPlay"], false);
    assert_eq!(body["AllowVideoStreamCopy"], true);
    assert!(plan.contract.remux && !plan.tsession.is_empty(), "{}", plan.url);
}

#[test]
fn force_retains_feed_limits_and_session_snapshot_across_retry_and_track_edits() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    ps.direct_play_mode = DirectPlayMode::Forced;
    restore_direct_play_mode(DirectPlayMode::Disabled);
    assert!(forced_direct_play(&ps));
    assert_eq!(current_retry_context(&ps, 123).direct_play_mode, DirectPlayMode::Forced);
    assert!(forced_direct_play(&ps.publication()));
    assert!(audio_track_direct_plays(&ps, "eac3", 8), "Force bypasses device channels");
    assert!(!audio_track_direct_plays(&ps, "dca", 6), "Force admits DTS only with a table DTS row (assumed caps have none)");
    assert!(!audio_track_direct_plays(&ps, "truehd", 8));
    assert!(!audio_track_direct_plays(&ps, "", 0));
    assert!(!video_feed_supported("vp9", crate::metadata::DvPresentation::NotDv, &nj_platform::devcaps::Caps::assumed()));
    let blocked_dv = crate::metadata::Dovi { present: true, profile: 5, bl_compat: 0, ..crate::metadata::Dovi::NONE }
        .presentation(false, nj_platform::devcaps::dv::DvCapability::Unsupported, true);
    assert!(!video_feed_supported("hevc", blocked_dv, &nj_platform::devcaps::Caps::assumed()));
    assert!(!video_feed_supported("av1", crate::metadata::DvPresentation::NotDv, &nj_platform::devcaps::Caps::assumed()), "Force never feeds AV1 to a set whose table lists no AV1 decoder");
    assert!(hls_abr_control(&ps).is_none());
    assert!(auto_original_watch(&ps).is_none());
    assert!(fallback_auto_to_hls(&mut ps, 1000, 0).is_none());
    assert!(transcode_seek(&mut ps, 0).is_none());
    assert!(recover_auto_to_original(&mut ps, 0).is_none());
    commit_audio_selection(&mut ps, CarriedAudio { sid: 9, ordinal: 0, codec: "truehd".into(), channels: 8, can_normalize_loudness: false, immersive: false });
    assert!(play_verdict(&ps).unwrap().contains("Force Direct Play is on"));
    assert_eq!(cur_audio_sid(&ps), 0, "refusing an unsupported track leaves the current selection intact");
    restore_direct_play_mode(DirectPlayMode::Auto);
}

#[test]
fn disabled_mode_refuses_an_original_only_url_without_a_pms_item() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    let mut env = ResolveEnv::snapshot(&ps, crate::stores::metadata::MetadataStore::default().view(), unregistered_sid(), "");
    env.direct_play_mode = DirectPlayMode::Disabled;
    let plan = build_stream("", "/movie.mkv", "h264", "aac", &env);
    assert!(plan.url.is_empty());
    assert_eq!(plan.verdict, Some(PlayVerdict::DirectPlayDisabled));
}

/// **Switch to Auto and play** (the failure read-out's fix for Force): a plain retry repeats the
/// failed attempt under Force — the same request, the same refusal — so the fix must resolve the
/// retry under the override, whatever the failed attempt's own snapshot says.
#[test]
fn the_play_automatically_retry_resolves_under_auto_not_the_failed_force() {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    ps.direct_play_mode = DirectPlayMode::Forced;
    assert_eq!(retry_context_with(&ps, 123, None).direct_play_mode, DirectPlayMode::Forced,
        "an ordinary retry is the SAME request");
    assert_eq!(retry_context_with(&ps, 123, Some(DirectPlayMode::Auto)).direct_play_mode, DirectPlayMode::Auto);
    assert_eq!(retry_context_with(&ps, 123, Some(DirectPlayMode::Auto)).resume_ns, 123);
}

// ---- a server that converts nothing (AIOStreams) -----------------------------------------------

/// One resolve against a server that converts nothing (`SupportsTranscoding:false`, no
/// `TranscodingUrl`) whose item's video is `vcodec` and whose one audio track is `acodec` — blank
/// where AIOStreams' file-name guess found nothing.
#[cfg(feature = "devtriggers")]
fn resolve_no_conversion(vcodec: &str, acodec: &str, configure: impl FnOnce(&mut ResolveEnv)) -> Plan {
    resolve_answered(vcodec, acodec, |info| info, configure)
}

/// [`resolve_no_conversion`] with the server's whole answer rewritten by `answer` first — to take
/// back the server's own direct play, or to make it refuse outright.
#[cfg(feature = "devtriggers")]
fn resolve_answered(
    vcodec: &str,
    acodec: &str,
    answer: impl FnOnce(String) -> String,
    configure: impl FnOnce(&mut ResolveEnv),
) -> Plan {
    let mut ps = PlaybackSession::IDLE;
    let _g = fresh_registry(&mut ps);
    assert!(nj_net::net::global_init());
    let audio = if acodec.is_empty() { String::new() } else { format!(r#","Codec":"{acodec}""#) };
    let streams = format!(r#"{{"Type":"Video","Codec":"{vcodec}","Index":0}},{{"Type":"Audio","Index":1{audio}}}"#);
    let info = answer(
        playback_info(true, "mkv", &streams, None)
            .replace(r#""SupportsTranscoding":true"#, r#""SupportsTranscoding":false"#),
    );
    let lb = JfLoopback::start(info, user_config(None, true, None, "Default"));
    let rk = jf_rk();
    let mut env = ResolveEnv::snapshot(&ps, crate::stores::metadata::MetadataStore::default().view(), lb.sid, &rk);
    let mut track = eac3_track();
    track.id = 2;
    track.codec = acodec.into();
    track.profile = String::new();
    let mut item = fourk_item(lb.sid, vec![track]);
    item.rk = rk.clone();
    item.width = 1920;
    item.height = 1080;
    env.cached_item = Some(item);
    configure(&mut env);
    let part = format!("/Videos/{JF_GUID}/stream.mkv?static=true&MediaSourceId={JF_GUID}");
    let plan = build_stream(&rk, &part, vcodec, acodec, &env);
    let _ = lb.finish();
    plan
}

/// The plan refused, naming the app's own decline of direct play as the reason, not the server.
#[cfg(feature = "devtriggers")]
fn declined(plan: &Plan, why: DirectPlayDecline) -> bool {
    plan.url.is_empty() && plan.verdict == Some(PlayVerdict::Declined(why))
}

/// The AIOStreams case: the audio states no codec, so the local gate cannot prove direct play and
/// asks for a conversion; the server has none to give, and the file plays as it is.
#[test]
#[cfg(feature = "devtriggers")]
fn a_source_declined_only_for_a_blank_audio_codec_plays_directly_from_a_server_that_converts_nothing() {
    let plan = resolve_no_conversion("hevc", "", |_| {});
    assert!(plan.url.contains("static=true"), "{} {:?}", plan.url, plan.verdict);
    assert!(plan.verdict.is_none(), "{:?}", plan.verdict);
}

/// The user's Disabled setting is an instruction, not a missing fact: it still refuses rather than
/// playing directly, and the refusal names the setting rather than blaming the server (#6).
#[test]
#[cfg(feature = "devtriggers")]
fn disabled_direct_play_still_refuses_on_a_server_that_converts_nothing() {
    let plan = resolve_no_conversion("hevc", "", |env| env.direct_play_mode = DirectPlayMode::Disabled);
    assert!(declined(&plan, DirectPlayDecline::Setting), "{} {:?}", plan.url, plan.verdict);
}

/// A video codec the panel cannot decode is a real incompatibility, however blank the audio is,
/// and the refusal says it is this TV's.
#[test]
#[cfg(feature = "devtriggers")]
fn a_known_unsupported_video_codec_still_refuses_on_a_server_that_converts_nothing() {
    for vcodec in ["vc1", "mpeg2video"] {
        let plan = resolve_no_conversion(vcodec, "", |_| {});
        assert!(declined(&plan, DirectPlayDecline::Video), "{vcodec}: {} {:?}", plan.url, plan.verdict);
    }
}

/// A KNOWN audio codec the panel refuses is a decline, not a gap.
#[test]
#[cfg(feature = "devtriggers")]
fn a_known_refused_audio_codec_still_refuses_on_a_server_that_converts_nothing() {
    let plan = resolve_no_conversion("hevc", "truehd", |_| {});
    assert!(declined(&plan, DirectPlayDecline::Audio), "{} {:?}", plan.url, plan.verdict);
}

/// An explicit quality rung the source cannot be shown to fit is the user's instruction too: it is
/// what kept the unproven file from playing as it is, so it is what the refusal names.
#[test]
#[cfg(feature = "devtriggers")]
fn an_explicit_quality_rung_still_refuses_on_a_server_that_converts_nothing() {
    let plan = resolve_no_conversion("hevc", "", |env| env.quality = Quality::P480);
    assert!(declined(&plan, DirectPlayDecline::Quality), "{} {:?}", plan.url, plan.verdict);
}

/// A relay forbids shipping the file's own bytes, whatever the server can or cannot convert.
#[test]
#[cfg(feature = "devtriggers")]
fn a_relay_still_refuses_on_a_server_that_converts_nothing() {
    let plan = resolve_no_conversion("hevc", "", |env| {
        crate::catalog::client_for(env.sid).unwrap().set_link(crate::catalog::probe::Location::Relay);
    });
    assert!(declined(&plan, DirectPlayDecline::Connection), "{} {:?}", plan.url, plan.verdict);
}

/// **The server's own failure stays the server's.** The app offered direct play (h264 + eac3 pass
/// every local gate); the SERVER withheld it and had no conversion either. Nothing the app
/// declined, so the read-out keeps naming the server.
#[test]
#[cfg(feature = "devtriggers")]
fn a_source_the_app_offered_for_direct_play_keeps_the_servers_refusal() {
    let plan = resolve_answered(
        "h264",
        "eac3",
        |info| info.replace(r#""SupportsDirectPlay":true"#, r#""SupportsDirectPlay":false"#),
        |_| {},
    );
    assert!(plan.url.is_empty(), "{}", plan.url);
    assert_eq!(plan.verdict, Some(PlayVerdict::Server(crate::catalog::Refusal::NoDeliveryMethod)));
}

/// A refusal the server stated itself (`ErrorCode`) is the server's, even when the app had also
/// declined direct play: the decline did not cause it.
#[test]
#[cfg(feature = "devtriggers")]
fn a_server_error_code_stays_the_servers_even_after_a_local_decline() {
    let plan = resolve_answered(
        "vc1",
        "truehd",
        |info| info.replacen('{', r#"{"ErrorCode":"NotAllowed","#, 1),
        |env| env.direct_play_mode = DirectPlayMode::Disabled,
    );
    assert!(plan.url.is_empty(), "{}", plan.url);
    assert_eq!(plan.verdict, Some(PlayVerdict::Server(crate::catalog::Refusal::NotAllowed)));
}

/// A server whose answer is unusable (a proxy's error page) made no refusal the app can name as
/// its own: no app-named verdict, whatever the app had declined.
#[test]
#[cfg(feature = "devtriggers")]
fn an_unusable_server_answer_is_never_named_as_the_apps_decline() {
    let plan = resolve_answered("vc1", "truehd", |_| "<html>502 Bad Gateway</html>".into(), |env| {
        env.direct_play_mode = DirectPlayMode::Disabled;
    });
    assert!(plan.url.is_empty(), "{}", plan.url);
    assert!(!matches!(plan.verdict, Some(PlayVerdict::Declined(_))), "{:?}", plan.verdict);
}

#[test]
fn only_a_blank_codec_makes_a_decline_unproven() {
    let blank = crate::metadata::Stream { codec: String::new(), ..Default::default() };
    let truehd = crate::metadata::Stream { codec: "truehd".into(), ..Default::default() };
    let blank_tracks = [blank.clone()];
    let base = Unproven {
        allowed: true, streamable: true, video_dp: true, vcodec: "hevc", dv_refused: false,
        audio_dp: false, tracks: &blank_tracks,
    };
    assert!(direct_play_unproven(&base), "blank audio, everything else passes");
    assert!(!direct_play_unproven(&Unproven { allowed: false, ..base }), "Disabled / relay / rung");
    assert!(!direct_play_unproven(&Unproven { streamable: false, ..base }), "container");
    assert!(!direct_play_unproven(&Unproven { video_dp: false, vcodec: "vc1", ..base }), "known video codec");
    assert!(direct_play_unproven(&Unproven { video_dp: false, vcodec: "", audio_dp: true, ..base }), "blank video");
    assert!(!direct_play_unproven(&Unproven { video_dp: false, vcodec: "", dv_refused: true, audio_dp: true, ..base }), "DV refusal");
    let mixed = [blank, truehd];
    assert!(!direct_play_unproven(&Unproven { tracks: &mixed, ..base }), "a known refused track beside a blank one");
    assert!(!direct_play_unproven(&Unproven { audio_dp: true, tracks: &[], ..base }), "nothing unknown");
}

/// **Which of the app's own gates declined direct play**, the one no other change could get past
/// named first: the source as this TV sees it, then the link, then the viewer's setting; the
/// quality rung only when the source's one failing gate was a codec it does not state (the rung is then what kept it from
/// playing as it is). Nothing when every gate passed, or when only a blank codec failed and nothing
/// else would have stopped the unproven play: that refusal is the server's.
#[test]
fn the_decline_names_the_first_local_gate_that_refused() {
    use DirectPlayDecline as D;
    let blank = crate::metadata::Stream { codec: String::new(), ..Default::default() };
    let truehd = crate::metadata::Stream { codec: "truehd".into(), ..Default::default() };
    let eac3 = crate::metadata::Stream { codec: "eac3".into(), ..Default::default() };
    let blank_tracks = [blank];
    let truehd_tracks = [truehd];
    let eac3_tracks = [eac3];
    let ok = DeclineFacts {
        mode: DirectPlayMode::Auto, link_allows: true, quality_allows: true, live: false,
        streamable: true, video_dp: true, vcodec: "hevc", dv_refused: false,
        audio_dp: true, tracks: &eac3_tracks,
    };
    assert_eq!(direct_play_decline(&ok), None, "every gate passed");
    assert_eq!(direct_play_decline(&DeclineFacts { mode: DirectPlayMode::Disabled, ..ok }), Some(D::Setting));
    assert_eq!(direct_play_decline(&DeclineFacts { mode: DirectPlayMode::Disabled, video_dp: false, vcodec: "vc1", ..ok }),
        Some(D::Video), "this TV's limit is named before a setting whose change could not lift it");
    assert_eq!(direct_play_decline(&DeclineFacts { mode: DirectPlayMode::Disabled, link_allows: false, ..ok }),
        Some(D::Connection), "so is the relay's");
    assert_eq!(direct_play_decline(&DeclineFacts { link_allows: false, video_dp: false, vcodec: "vc1", ..ok }),
        Some(D::Video), "and the TV's before the relay's");
    assert_eq!(direct_play_decline(&DeclineFacts { mode: DirectPlayMode::Disabled, audio_dp: false, tracks: &blank_tracks, ..ok }),
        Some(D::Setting), "a blank codec alone would have played under Auto");
    assert_eq!(direct_play_decline(&DeclineFacts { link_allows: false, ..ok }), Some(D::Connection));
    assert_eq!(direct_play_decline(&DeclineFacts { streamable: false, ..ok }), Some(D::Container));
    assert_eq!(direct_play_decline(&DeclineFacts { video_dp: false, vcodec: "vc1", ..ok }), Some(D::Video));
    assert_eq!(direct_play_decline(&DeclineFacts { video_dp: false, vcodec: "", dv_refused: true, ..ok }), Some(D::Video),
        "a Dolby Vision refusal is the TV's, codec named or not");
    assert_eq!(direct_play_decline(&DeclineFacts { audio_dp: false, tracks: &truehd_tracks, ..ok }), Some(D::Audio));
    assert_eq!(direct_play_decline(&DeclineFacts { audio_dp: false, tracks: &blank_tracks, ..ok }), None,
        "only a blank codec failed: the unproven play was allowed");
    assert_eq!(direct_play_decline(&DeclineFacts { audio_dp: false, tracks: &blank_tracks, quality_allows: false, ..ok }),
        Some(D::Quality), "the rung is what stopped the unproven play");
    assert_eq!(direct_play_decline(&DeclineFacts { video_dp: false, vcodec: "", quality_allows: false, ..ok }),
        Some(D::Quality), "a blank video codec likewise");
    assert_eq!(direct_play_decline(&DeclineFacts { quality_allows: false, ..ok }), None,
        "a rung alone never declines direct play here: the server applies it");
    assert_eq!(direct_play_decline(&DeclineFacts { live: true, video_dp: false, vcodec: "vc1", ..ok }), None,
        "a live channel is judged by the server, not by the source gates");
    assert_eq!(direct_play_decline(&DeclineFacts { live: true, link_allows: false, ..ok }), Some(D::Connection));
}
