use iced::widget::svg;
use iced::{Color, Element, Length};

const PLAY_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M4 2.8a.8.8 0 0 1 1.22-.68l8.1 5.2a.8.8 0 0 1 0 1.36l-8.1 5.2A.8.8 0 0 1 4 13.2V2.8z"/></svg>"#;
const STOP_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect fill="white" x="3" y="3" width="10" height="10" rx="1.8"/></svg>"#;
const LIGHTNING_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M9.3 1.3a.5.5 0 0 0-.9-.2L3.2 8.2a.5.5 0 0 0 .4.8h3.7l-.6 5.7a.5.5 0 0 0 .9.2l5.2-7.1a.5.5 0 0 0-.4-.8H8.7l.6-5.7z"/></svg>"#;
const REFRESH_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M8 2.2A5.8 5.8 0 1 0 13.7 9a.75.75 0 1 0-1.48-.24A4.3 4.3 0 1 1 8 3.7c1.22 0 2.32.51 3.1 1.32L9.4 6.5h4.3V2.2l-1.52 1.52A5.77 5.77 0 0 0 8 2.2z"/></svg>"#;
const CHEVRON_DOWN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M3.7 5.7a.75.75 0 0 1 1.06 0L8 8.94l3.24-3.24a.75.75 0 1 1 1.06 1.06l-3.77 3.77a.75.75 0 0 1-1.06 0L3.7 6.76a.75.75 0 0 1 0-1.06z"/></svg>"#;
const EDIT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M11.6 2.1a1.5 1.5 0 0 1 2.12 2.12l-7.5 7.5-2.95.83.83-2.95 7.5-7.5zM2.5 13.5h11v1.2h-11v-1.2z"/></svg>"#;
const CLOSE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M4.22 3.16a.75.75 0 0 0-1.06 1.06L6.94 8l-3.78 3.78a.75.75 0 1 0 1.06 1.06L8 9.06l3.78 3.78a.75.75 0 1 0 1.06-1.06L9.06 8l3.78-3.78a.75.75 0 0 0-1.06-1.06L8 6.94 4.22 3.16z"/></svg>"#;
const CHECKBOX_EMPTY_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M3.5 2h9A1.5 1.5 0 0 1 14 3.5v9a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 12.5v-9A1.5 1.5 0 0 1 3.5 2zm0 1.3a.2.2 0 0 0-.2.2v9c0 .11.09.2.2.2h9a.2.2 0 0 0 .2-.2v-9a.2.2 0 0 0-.2-.2h-9z"/></svg>"#;
const CHECKBOX_CHECKED_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M3.5 2h9A1.5 1.5 0 0 1 14 3.5v9a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 12.5v-9A1.5 1.5 0 0 1 3.5 2zm7.8 3.7a.75.75 0 0 0-1.06 0L7 8.94 5.76 7.7a.75.75 0 1 0-1.06 1.06l1.77 1.77a.75.75 0 0 0 1.06 0l3.77-3.77a.75.75 0 0 0 0-1.06z"/></svg>"#;
const FLUTTER_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M9.4 1.2L2.6 8l2.1 2.1 8.9-8.9H9.4zm0 6.5L5.8 11.3l3.6 3.5h4.2l-3.6-3.5 3.6-3.6H9.4z"/></svg>"#;
const ANDROID_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M11.2 4.9l1-1.7a.4.4 0 1 0-.7-.4l-1.05 1.8a5.8 5.8 0 0 0-4.9 0L4.5 2.8a.4.4 0 1 0-.7.4l1 1.7A5.4 5.4 0 0 0 2 9.6V12a.8.8 0 0 0 .8.8h10.4a.8.8 0 0 0 .8-.8V9.6a5.4 5.4 0 0 0-2.8-4.7zM5.7 9a.75.75 0 1 1 0-1.5.75.75 0 0 1 0 1.5zm4.6 0a.75.75 0 1 1 0-1.5.75.75 0 0 1 0 1.5z"/></svg>"#;
const DOT_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle fill="white" cx="8" cy="8" r="4.5"/></svg>"#;
const ARROW_DOWN_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="white" d="M8 2.5a.75.75 0 0 1 .75.75v7.44l2.72-2.72a.75.75 0 1 1 1.06 1.06l-4 4a.75.75 0 0 1-1.06 0l-4-4a.75.75 0 1 1 1.06-1.06l2.72 2.72V3.25A.75.75 0 0 1 8 2.5z"/></svg>"#;
const PAUSE_SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect fill="white" x="4" y="3" width="2.8" height="10" rx="0.8"/><rect fill="white" x="9.2" y="3" width="2.8" height="10" rx="0.8"/></svg>"#;

fn render_svg<'a, Message: 'a>(bytes: &'static [u8], size: f32, color: Color) -> Element<'a, Message> {
    svg(svg::Handle::from_memory(bytes))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

pub fn play<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(PLAY_SVG, size, color)
}

pub fn stop<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(STOP_SVG, size, color)
}

pub fn lightning<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(LIGHTNING_SVG, size, color)
}

pub fn refresh<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(REFRESH_SVG, size, color)
}

pub fn chevron_down<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(CHEVRON_DOWN_SVG, size, color)
}

pub fn edit<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(EDIT_SVG, size, color)
}

pub fn close<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(CLOSE_SVG, size, color)
}

pub fn checkbox<'a, M: 'a>(checked: bool, size: f32, color: Color) -> Element<'a, M> {
    render_svg(
        if checked {
            CHECKBOX_CHECKED_SVG
        } else {
            CHECKBOX_EMPTY_SVG
        },
        size,
        color,
    )
}

pub fn flutter<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(FLUTTER_SVG, size, color)
}

pub fn android<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(ANDROID_SVG, size, color)
}

pub fn dot<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(DOT_SVG, size, color)
}

pub fn arrow_down<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(ARROW_DOWN_SVG, size, color)
}

pub fn pause<'a, M: 'a>(size: f32, color: Color) -> Element<'a, M> {
    render_svg(PAUSE_SVG, size, color)
}
