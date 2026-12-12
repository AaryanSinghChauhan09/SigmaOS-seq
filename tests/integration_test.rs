use pretty_assertions::assert_eq;
use sigmaos_seq::{render, sequence, SeqOpts};

#[test]
fn basic_sequence() {
    assert_eq!(sequence(1.0, 1.0, 5.0), vec![1.0, 2.0, 3.0, 4.0, 5.0]);
}

#[test]
fn descending() {
    assert_eq!(sequence(5.0, -1.0, 1.0), vec![5.0, 4.0, 3.0, 2.0, 1.0]);
}

#[test]
fn empty_when_wrong_direction() {
    assert!(sequence(5.0, 1.0, 1.0).is_empty());
}

#[test]
fn render_lines() {
    let o = SeqOpts {
        sep: "\n".into(),
        ..Default::default()
    };
    assert_eq!(render(1.0, 1.0, 3.0, &o), "1\n2\n3\n");
}

#[test]
fn separator_option() {
    let o = SeqOpts {
        sep: " ".into(),
        ..Default::default()
    };
    assert_eq!(render(1.0, 2.0, 5.0, &o), "1 3 5\n");
}

#[test]
fn equal_width() {
    let o = SeqOpts {
        sep: "\n".into(),
        equal_width: true,
        ..Default::default()
    };
    assert_eq!(render(8.0, 1.0, 10.0, &o), "08\n09\n10\n");
}
