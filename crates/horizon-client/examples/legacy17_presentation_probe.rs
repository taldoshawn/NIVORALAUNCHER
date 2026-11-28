//! Native 1.7 Session boundary: real login, presentation events and sign replies.
//! Uses disposable in-memory peers; no display, account or player data is read.
use horizon_client::net::{Event, Session};
use horizon_protocol::{
    buf::{Reader, Writer},
    connection::{Connection, Pipe},
    crypto::{offline_uuid, uuid_string},
    legacy17::{
        Version,
        presentation::{MapUpdate, Packet},
    },
    packets::{configuration::ClientInformation, handshake, play},
    text::Language,
};
use std::{
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

fn send(conn: &mut Connection, id: i32, payload: &[u8]) {
    let mut w = Writer::new();
    w.varint(id);
    w.bytes(payload);
    conn.send(&w.data).unwrap();
}
fn run(version: Version) {
    let (client, server) = Pipe::pair();
    let peer = thread::spawn(move || {
        let mut conn = Connection::local(server);
        conn.reader
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let (id, body) = conn.recv().unwrap();
        let handshake::Serverbound::Intention(h) =
            handshake::Serverbound::decode(id, &body).unwrap()
        else {
            panic!("missing handshake");
        };
        assert_eq!(h.protocol, version.protocol());
        let (id, body) = conn.recv().unwrap();
        assert_eq!(id, 0);
        assert_eq!(Reader::new(&body).string(16).unwrap(), "Session17");
        let mut success = Writer::new();
        success.string(&uuid_string(offline_uuid("Session17")));
        success.string("Session17");
        send(&mut conn, 2, &success.data);
        let mut join = Writer::new();
        join.i32(0);
        join.u8(1);
        join.i8(0);
        join.u8(0);
        join.u8(20);
        join.string("flat");
        send(&mut conn, 1, &join.data);
        let (id, body) = conn.recv().unwrap();
        assert_eq!(id, 0x17);
        let mut r = Reader::new(&body);
        assert_eq!(r.string(20).unwrap(), "MC|Brand");
        assert_eq!(r.i16().unwrap(), 6);
        assert_eq!(r.rest(), b"Nivora");
        send(&mut conn, 0x3f, b"\x08MC|Brand\x00\x07vanilla");
        send(&mut conn, 0x0d, &[0, 0, 1, 2, 0, 1, 0, 3]);
        send(&mut conn, 0x1b, &[0, 0, 1, 2, 0, 0, 0, 0, 1]);
        let mut sound = Writer::new();
        sound.string("random.orb");
        sound.i32(12);
        sound.i32(512);
        sound.i32(-4);
        sound.f32(0.25);
        sound.u8(128);
        send(&mut conn, 0x29, &sound.data);
        send(&mut conn, 0x34, &[128, 1, 0, 2, 2, 4]);
        send(&mut conn, 0x34, &[128, 1, 0, 5, 0, 9, 126, 8, 9]);
        let sign = [
            255, 255, 255, 252, 0, 70, 0, 0, 0, 9, 2, b'H', b'i', 0, 1, b'x', 0,
        ];
        send(&mut conn, 0x33, &sign);
        let mut editor = Writer::new();
        editor.i32(-4);
        editor.i32(70);
        editor.i32(9);
        send(&mut conn, 0x36, &editor.data);
        let (id, body) = conn.recv().unwrap();
        assert_eq!(id, 0x12);
        let mut r = Reader::new(&body);
        assert_eq!(
            (r.i32().unwrap(), r.i16().unwrap(), r.i32().unwrap()),
            (-4, 70, 9)
        );
        for line in ["saved", "", "🙂", "last"] {
            assert_eq!(r.string(15).unwrap(), line);
        }
        assert_eq!(r.remaining(), 0);
        // An owned presentation frame with trailing data must disconnect, not
        // disappear through the old 'unknown protocol-47 packet' path.
        let mut malformed = sign.to_vec();
        malformed.push(0);
        send(&mut conn, 0x33, &malformed);
        assert!(conn.recv().is_err());
    });
    let session = Session::connect_local_legacy17(
        version,
        client,
        "Session17",
        ClientInformation::new(2),
        Arc::new(Language::new()),
        PathBuf::new(),
    );
    let mut seen = [false; 8];
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            Instant::now() < deadline,
            "missing presentation or disconnect"
        );
        for event in session.poll() {
            match event {
                Event::Brand(brand) => {
                    assert_eq!(brand, "vanilla");
                    seen[0] = true;
                }
                Event::Legacy17Presentation(packet) => match packet {
                    Packet::Collect {
                        item: 258,
                        collector: 65539,
                    } => seen[1] = true,
                    Packet::Attach {
                        entity: 258,
                        vehicle: 0,
                        leash: true,
                    } => seen[2] = true,
                    Packet::Sound {
                        name,
                        position,
                        volume,
                        pitch,
                    } => {
                        assert_eq!(
                            (name.as_str(), position, volume, pitch),
                            ("random.orb", [12, 512, -4], 0.25, 128. / 63.)
                        );
                        seen[3] = true;
                    }
                    Packet::Map {
                        id: 128,
                        update: MapUpdate::Scale(4),
                    } => seen[4] = true,
                    Packet::Map {
                        id: 128,
                        update:
                            MapUpdate::Column {
                                x: 9,
                                y: 126,
                                colors,
                            },
                    } => {
                        assert_eq!(colors, [8, 9]);
                        seen[5] = true;
                    }
                    Packet::Sign { position, lines } => {
                        assert_eq!(position, [-4, 70, 9]);
                        assert_eq!(lines, ["Hi", "", "x", ""].map(str::to_owned));
                        seen[6] = true;
                    }
                    Packet::OpenSign { position } => {
                        assert_eq!(position, [-4, 70, 9]);
                        seen[7] = true;
                        for (front, lines) in [
                            (
                                false,
                                [
                                    "ignored".to_owned(),
                                    String::new(),
                                    String::new(),
                                    String::new(),
                                ],
                            ),
                            (
                                true,
                                [
                                    "too long for 1.7!".to_owned(),
                                    String::new(),
                                    String::new(),
                                    String::new(),
                                ],
                            ),
                            (true, ["saved", "", "🙂", "last"].map(str::to_owned)),
                        ] {
                            session.send(play::Serverbound::SignUpdate(play::SignUpdate {
                                pos: position,
                                front,
                                lines,
                            }));
                        }
                    }
                    other => panic!("unexpected presentation: {other:?}"),
                },
                Event::Disconnected {
                    reason,
                    from_server,
                    ..
                } => {
                    assert!(seen.into_iter().all(|s| s));
                    assert!(!from_server);
                    assert!(reason.contains("trailing"), "{reason}");
                    peer.join().unwrap();
                    return;
                }
                _ => {}
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
}
fn main() {
    for version in [Version::V1_7_2, Version::V1_7_10] {
        run(version);
        println!(
            "protocol {}: Session presentation and native sign reply passed",
            version.protocol()
        );
    }
}
