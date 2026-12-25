//! A cinematic is read and sampled in time.

use ferrum_engine::Cinematic;

const TEXT: &str = r#"{
    "duration": 2.0,
    "camera": {
        "target": "Cam",
        "keys": [
            { "at": 2.0, "location": [1000.0, 0.0, 0.0] },
            { "at": 0.0, "location": [0.0, 0.0, 0.0] }
        ]
    },
    "actors": [
        {
            "target": "Robot",
            "keys": [
                { "at": 0.0, "location": [0.0, 0.0, 0.0] },
                { "at": 1.0, "location": [0.0, 0.0, 500.0] },
                { "at": 2.0, "location": [0.0, 0.0, 0.0] }
            ]
        }
    ],
    "sounds": [
        { "at": 1.0, "sound": "fire", "location": [0.0, 0.0, 100.0] }
    ]
}"#;

#[test]
fn reads_the_keys_in_time_order() {
    let cinematic = Cinematic::parse(TEXT).unwrap();
    let frame = cinematic.sample(0.5);
    let camera = frame.camera.expect("a camera track");
    assert_eq!(camera.translation.x, 250.0);
    let robot = frame
        .actors
        .iter()
        .find(|(name, _)| name == "Robot")
        .expect("the robot")
        .1;
    assert_eq!(robot.translation.z, 250.0);
}

#[test]
fn smooth_eases_at_both_ends() {
    let text = r#"{
        "duration": 1.0,
        "actors": [
            {
                "target": "A",
                "keys": [
                    { "at": 0.0, "location": [0.0, 0.0, 0.0] },
                    { "at": 1.0, "location": [100.0, 0.0, 0.0], "ease": "smooth" }
                ]
            }
        ]
    }"#;
    let cinematic = Cinematic::parse(text).unwrap();
    let a = cinematic.sample(0.25).actors[0].1;
    assert!((a.translation.x - 15.625).abs() < 0.001, "got {}", a.translation.x);
}

#[test]
fn sounds_come_at_their_time() {
    let cinematic = Cinematic::parse(TEXT).unwrap();
    assert!(cinematic.sample(0.5).sounds.is_empty());
    assert_eq!(cinematic.sample(1.0).sounds.len(), 1);
    assert_eq!(cinematic.sample(3.0).sounds.len(), 1);
}

#[test]
fn refuses_garbage() {
    assert!(Cinematic::parse("{ \"duration\": oops }").is_err());
}