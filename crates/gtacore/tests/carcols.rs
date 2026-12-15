//! carcols.dat combinations and painting.
use gtacore::data::carcols;

const TEXT: &str = "# comment\ncol\n0,0,0 # 0 black\n245,245,245\t# 1 white\n42.119,161 # 2 blue\nend\ncar\nadmiral, 1,2, 0,0\ncamper, 1,1\nend\ncar4\ncamper, 2,1,0,1\nend\n";

#[test]
fn combinations_of_a_model() {
    let a = carcols::combinations(TEXT, "Admiral");
    assert_eq!(a.len(), 2);
    assert_eq!(a[0].indices, [1, 2]);
    assert_eq!(a[0].colours, [[245, 245, 245], [42, 119, 161]]);
    assert_eq!(carcols::combinations(TEXT, "camper")[0].indices, [2, 1, 0, 1]);
    assert!(carcols::combinations(TEXT, "nothing").is_empty());
}

#[test]
fn only_marker_colours_are_painted() {
    let paint = carcols::combinations(TEXT, "admiral").remove(0);
    assert_eq!(carcols::painted([60, 255, 0, 200], &paint), [245, 245, 245, 200]);
    assert_eq!(carcols::painted([255, 0, 175, 255], &paint), [42, 119, 161, 255]);
    assert_eq!(carcols::painted([0, 255, 255, 255], &paint), [0, 255, 255, 255]); // no third colour
    assert_eq!(carcols::painted([255, 175, 0, 255], &paint), [255, 255, 255, 255]); // a light
    assert_eq!(carcols::painted([94, 94, 94, 255], &paint), [94, 94, 94, 255]);
}
