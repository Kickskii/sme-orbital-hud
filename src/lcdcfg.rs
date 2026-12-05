use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::Event;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudState {
    pub app_name: String,
    pub app_exe_path: String,
    pub rot: bool,
    pub pan: bool,
    pub dom: bool,
    pub button_style: String,
    pub button_list: Vec<String>,
    pub pressed_keys: BTreeSet<String>,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            app_name: "SpaceMouse Enterprise".to_string(),
            app_exe_path: String::new(),
            rot: true,
            pan: false,
            dom: false,
            button_style: "IconsAndText".to_string(),
            button_list: Vec::new(),
            pressed_keys: BTreeSet::new(),
        }
    }
}

impl HudState {
    pub fn base_key(&self, extra_profile_key: &str) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.app_name,
            self.app_exe_path,
            self.rot,
            self.pan,
            self.dom,
            self.button_style,
            self.button_list.join(","),
            extra_profile_key
        )
    }

    pub fn state_key(&self, extra_profile_key: &str) -> String {
        let pressed: Vec<&str> = self.pressed_keys.iter().map(|s| s.as_str()).collect();
        format!("{}|{}", self.base_key(extra_profile_key), pressed.join(","))
    }
}

pub fn read_lcd_cfg_file(path: &Path) -> Result<HudState, ()> {
    if !path.exists() {
        return Ok(HudState::default());
    }

    let mut xml = None;
    for i in 0..3 {
        if let Ok(s) = fs::read_to_string(path)
            && !s.trim().is_empty()
        {
            xml = Some(s);
            break;
        }
        if i < 2 {
            thread::sleep(Duration::from_millis(4));
        }
    }

    let Some(xml) = xml else {
        return Err(());
    };
    parse_lcd_cfg_xml(&xml).map_err(|_| ())
}

pub fn parse_lcd_cfg_xml(xml: &str) -> Result<HudState, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut state = HudState::default();
    let mut path: Vec<String> = Vec::new();
    let mut buf = Vec::new();

    let mut cur_v3dk = String::new();
    let mut cur_pressed = false;
    let mut in_button = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name().as_ref().to_string();
                if name == "Button" && path.last().is_some_and(|p| p == "Device") {
                    in_button = true;
                    cur_v3dk.clear();
                    cur_pressed = false;
                }
                path.push(name);
            }
            Ok(Event::End(e)) => {
                let name = e.name().as_ref().to_string();
                if name == "Button" && in_button {
                    let key = cur_v3dk.trim().to_string();
                    if !key.is_empty() {
                        if cur_pressed {
                            state.pressed_keys.insert(key.to_ascii_uppercase());
                        }
                        state.button_list.push(key);
                    }
                    in_button = false;
                }
                path.pop();
            }
            Ok(Event::Empty(e)) => {
                let name = e.name().as_ref().to_string();
                if name == "Button" && in_button {
                    in_button = false;
                }
            }
            Ok(Event::Text(e)) => {
                let raw = e.as_ref();
                let text = quick_xml::escape::unescape(raw)
                    .map(|c| c.into_owned())
                    .unwrap_or_else(|_| raw.to_string())
                    .trim()
                    .to_string();
                if text.is_empty() {
                    buf.clear();
                    continue;
                }

                match path.as_slice() {
                    [.., parent, leaf] if parent == "Layout" && leaf == "ButtonStyle" => {
                        state.button_style = text;
                    }
                    [.., parent, leaf] if parent == "Filters" && leaf == "Rotation" => {
                        state.rot = parse_bool(&text, true);
                    }
                    [.., parent, leaf] if parent == "Filters" && leaf == "PanZoom" => {
                        state.pan = parse_bool(&text, false);
                    }
                    [.., parent, leaf] if parent == "Filters" && leaf == "Dominant" => {
                        state.dom = parse_bool(&text, false);
                    }
                    [.., parent, leaf] if parent == "InfoLine" && leaf == "Text" => {
                        state.app_name = text;
                    }
                    [.., parent, leaf]
                        if parent == "InfoLine"
                            && leaf == "ApplicationName"
                            && state.app_name == "SpaceMouse Enterprise" =>
                    {
                        state.app_name = text;
                    }
                    [.., gp, parent, leaf]
                        if gp == "InfoLine" && parent == "Image" && leaf == "Source" =>
                    {
                        state.app_exe_path = text;
                    }
                    [.., parent, leaf] if in_button && parent == "Button" && leaf == "V3DK" => {
                        cur_v3dk = text;
                    }
                    [.., parent, leaf] if in_button && parent == "Button" && leaf == "Pressed" => {
                        cur_pressed = parse_bool(&text, false);
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("XML parse error: {e}")),
            _ => {}
        }
        buf.clear();
    }

    Ok(state)
}

fn parse_bool(s: &str, fallback: bool) -> bool {
    if s.eq_ignore_ascii_case("true") {
        true
    } else if s.eq_ignore_ascii_case("false") {
        false
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_lcdcfg_with_pressed_keys_and_filters() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LCDCfg>
<Device>
  <Layout><ButtonStyle>IconsAndText</ButtonStyle></Layout>
  <Filters><Rotation>true</Rotation><PanZoom>true</PanZoom><Dominant>false</Dominant></Filters>
  <InfoLine>
    <Text>ZBrush</Text>
    <ButtonPressed>V3DK_5</ButtonPressed>
    <ApplicationName>ZBrush</ApplicationName>
    <Image><Source>C:\Program Files\ZBrush\ZBrush.exe</Source></Image>
  </InfoLine>
  <Button><V3DK>V3DK_1</V3DK></Button>
  <Button><V3DK>V3DK_2</V3DK><Pressed>true</Pressed></Button>
</Device>
</LCDCfg>"#;

        let state = parse_lcd_cfg_xml(xml).expect("parse");
        assert_eq!(state.app_name, "ZBrush");
        assert!(state.rot);
        assert!(state.pan);
        assert!(!state.dom);
        assert_eq!(state.button_style, "IconsAndText");
        assert!(state.pressed_keys.contains("V3DK_2"));
        assert!(!state.pressed_keys.contains("V3DK_5")); // Intentionally ignored laggy field
    }
}
