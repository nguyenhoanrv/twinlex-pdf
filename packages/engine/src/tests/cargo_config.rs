//! What `.cargo/config.toml` at the root of the repository promises.

/// Without the headers in this folder the engine does not compile on Windows.
#[test]
fn the_headers_of_zlib_are_those_of_the_crate_in_use() {
    let (config, lock) = (include_str!("../../../../.cargo/config.toml"), include_str!("../../Cargo.lock"));
    let version = lock.lines().skip_while(|line| *line != r#"name = "libz-sys""#).nth(1).unwrap();
    let version = version.strip_prefix("version = \"").unwrap().trim_end_matches('"');
    assert!(config.contains(&format!("\"-I../libz-sys-{version}/src/zlib\"")), "libz-sys is {version} now");
}
