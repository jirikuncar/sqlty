use sqlty_python::utf16::Utf16;

#[test]
fn byte_inverts_at() {
    let source = "é = '𝄞' + x";
    let units = Utf16::new(source);
    for (byte, _) in source.char_indices() {
        assert_eq!(units.byte(units.at(byte)), byte);
    }
}
