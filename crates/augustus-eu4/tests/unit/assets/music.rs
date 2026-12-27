// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::fs;

fn tracks(songs: Option<&str>) -> Vec<MusicTrackRule> {
    let root = tempfile::tempdir().unwrap();
    let music = root.path().join("music");
    fs::create_dir(&music).unwrap();
    fs::write(
        music.join("music.asset"),
        r#"music = { name = "maintheme" file = "theme.ogg" }
           music = { name = "peace" file = "peace.ogg" }
           music = { name = "event" file = "event.ogg" }"#,
    )
    .unwrap();
    if let Some(songs) = songs {
        fs::write(music.join("songs.txt"), songs).unwrap();
    }
    catalog(&ContentStack::single_base(root.path()))
}

#[test]
fn menu_theme_needs_no_song_rule_but_other_tracks_do() {
    for songs in [None, Some("song = { name = peace }")] {
        let catalog = tracks(songs);
        let names: Vec<_> = catalog.iter().map(|track| track.name.as_str()).collect();
        let mut expected = vec!["maintheme"];
        if songs.is_some() {
            expected.push("peace");
        }
        assert_eq!(names, expected);
        assert_eq!(catalog[0].file, "theme.ogg");
        assert!(catalog[0].modifiers.is_empty());
        assert!(
            catalog
                .iter()
                .all(|track| track.channel == "CHANNEL_music_songs")
        );
    }
}

#[test]
fn playlist_uses_song_order_and_original_display_time() {
    let catalog = tracks(Some("song = { name = peace } song = { name = event }"));
    assert_eq!(
        catalog
            .iter()
            .map(|track| track.name.as_str())
            .collect::<Vec<_>>(),
        ["maintheme", "peace", "event"]
    );

    fn page(samples: i64, flags: u8, packet: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 28];
        bytes[..4].copy_from_slice(b"OggS");
        bytes[5] = flags;
        bytes[6..14].copy_from_slice(&samples.to_le_bytes());
        bytes[26] = 1;
        bytes[27] = packet.len() as u8;
        bytes.extend(packet);
        bytes
    }
    let mut identification = [0; 30];
    identification[..7].copy_from_slice(b"\x01vorbis");
    identification[12..16].copy_from_slice(&48_000_u32.to_le_bytes());
    let mut audio = [page(0, 2, &identification), page(120_000, 0, &[0])].concat();
    assert_eq!(vorbis_duration(Cursor::new(&audio)), Some(2.5));
    audio.extend(page(144_000, 4, &[0]));
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("music")).unwrap();
    fs::write(root.path().join("music/track.ogg"), audio).unwrap();
    assert_eq!(
        playlist_duration(&ContentStack::single_base(root.path()), "track.ogg"),
        2.5
    );
}

#[test]
fn negative_factors_are_zero_and_unknown_modifiers_are_skipped() {
    let catalog = tracks(Some(
        "song = { name = peace chance = {
            modifier = { factor = -2 }
            modifier = { factor = 5 mod_trigger = yes }
            modifier = { factor = 2 is_at_war = yes }
        } }",
    ));
    let peace = catalog.iter().find(|track| track.name == "peace").unwrap();
    assert_eq!(peace.modifiers.len(), 2);
    assert_eq!(peace.modifiers[0].factor_milli, 0);
    assert_eq!(peace.modifiers[1].factor_milli, 2000);
    assert_eq!(peace.modifiers[1].is_at_war, Some(true));
}
