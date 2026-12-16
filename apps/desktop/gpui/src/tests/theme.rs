use super::*;

fn hex(color: Rgba) -> u32 {
    let byte = |x: f32| (x * 255.).round() as u32;
    byte(color.r) << 16 | byte(color.g) << 8 | byte(color.b)
}

#[test]
fn mixing_two_colors_weighs_them_as_css_does() {
    let mixed = mix(rgb(0xffffff), 0.25, rgb(0x000000));
    assert_eq!(hex(mixed), 0x404040);
    assert_eq!(mixed.a, 1.);
}

#[test]
fn mixing_with_transparent_keeps_the_color_and_fades_it() {
    let faded = alpha(rgb(0xececec), 0.06);
    assert_eq!(hex(faded), 0xececec);
    assert!((faded.a - 0.06).abs() < 1e-6);
}

#[test]
fn classic_keeps_its_own_derived_tokens() {
    let tokens = Tokens::resolve(SkinId::Classic, Detail::Simple, &[]);
    assert_eq!(tokens.deep, Into::<Hsla>::into(rgb(0x131313)));
    assert_eq!(tokens.hover, Into::<Hsla>::into(rgb(0x1f1f1f)));
    assert_eq!(tokens.radius_sm, px(8.));
    assert_eq!(tokens.label_case, LabelCase::Upper);
}

#[test]
fn a_skin_without_them_derives_them_from_root() {
    let tokens = Tokens::resolve(SkinId::Linear, Detail::Simple, &[]);
    let deep = mix(rgb(0x0f1011), 0.8, rgb(0x000000));
    assert_eq!(tokens.deep, Into::<Hsla>::into(deep));
    assert_eq!(tokens.radius_sm, px(6.));
    assert_eq!(tokens.radius_lg, px(12.));
}

#[test]
fn the_body_font_is_the_first_one_installed() {
    let installed = vec!["IBM Plex Sans".to_owned()];
    assert_eq!(pick_font(PLEX_SANS, &installed).as_ref(), "IBM Plex Sans");
    assert_eq!(pick_font(PLEX_SANS, &[]).as_ref(), SYSTEM_FONT);
    assert_eq!(pick_font(MONO, &["Menlo".to_owned()]).as_ref(), "Menlo");
}
