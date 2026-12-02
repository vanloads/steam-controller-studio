//! Turns a parsed Steam Input layout into button remaps for a profile.
//!
//! Only what the Studio can express is imported: for each physical button, the first binding of
//! its "normal press" activator, as a pad button, key or mouse button. Everything else (action
//! sets, layers, mode shifts, menus, movement modes, long presses...) is listed in
//! [`Preview::skipped`] with the reason. Never produces a program or website launch.

use super::vdf::Value;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Mapped {
    /// Our button id ("L4", "A", ...).
    pub from: String,
    /// Our target id ("X", "Key:KeyW", "Mouse:Left", ...).
    pub to: String,
    /// Where it came from, in plain words ("back left upper, full press: key_press W").
    pub source: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Skipped {
    pub what: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Preview {
    pub name: String,
    pub controller_type: String,
    pub mapped: Vec<Mapped>,
    pub skipped: Vec<Skipped>,
    /// Bindings that just keep a button doing what it does already (A acts as A).
    pub unchanged: usize,
    /// A heads-up shown above the preview (layout is for another controller, etc.).
    pub warning: Option<String>,
}

impl Preview {
    fn skip(&mut self, what: impl Into<String>, why: &str) {
        self.skipped.push(Skipped { what: what.into(), why: why.into() });
    }
}

/// The layout's title, looking `#Token` titles up in its English localization.
pub fn title_of(cm: &Value) -> Option<String> {
    let t = cm.str_of("title")?.trim();
    if let Some(tok) = t.strip_prefix('#') {
        let loc = cm.get("localization")?.get("english")?;
        let found = loc.str_of(tok).or_else(|| loc.str_of("title"));
        return found.map(str::to_owned).filter(|s| !s.is_empty());
    }
    (!t.is_empty()).then(|| t.to_owned())
}

/// (Steam source, Steam input, our button).
const BUTTONS: &[(&str, &str, &str)] = &[
    ("button_diamond", "button_a", "A"),
    ("button_diamond", "button_b", "B"),
    ("button_diamond", "button_x", "X"),
    ("button_diamond", "button_y", "Y"),
    ("switch", "button_escape", "Menu"),
    ("switch", "button_menu", "View"),
    ("switch", "left_bumper", "Lb"),
    ("switch", "right_bumper", "Rb"),
    ("switch", "button_back_left_upper", "L4"),
    ("switch", "button_back_left", "L5"),
    ("switch", "button_back_right_upper", "R4"),
    ("switch", "button_back_right", "R5"),
    ("switch", "button_capture", "Qam"),
    ("dpad", "dpad_north", "DpadUp"),
    ("dpad", "dpad_south", "DpadDown"),
    ("dpad", "dpad_east", "DpadRight"),
    ("dpad", "dpad_west", "DpadLeft"),
    ("joystick", "click", "L3"),
    ("right_joystick", "click", "R3"),
    ("left_trackpad", "click", "LeftPadClick"),
    ("right_trackpad", "click", "RightPadClick"),
    ("left_trigger", "click", "LeftTriggerClick"),
    ("left_trigger", "edge", "LeftTriggerClick"),
    ("right_trigger", "click", "RightTriggerClick"),
    ("right_trigger", "edge", "RightTriggerClick"),
];

/// (Steam binding kind, its argument, our target) for the kinds with a fixed set of arguments.
const TARGETS: &[(&str, &str, &str)] = &[
    ("xinput_button", "A", "A"),
    ("xinput_button", "B", "B"),
    ("xinput_button", "X", "X"),
    ("xinput_button", "Y", "Y"),
    ("xinput_button", "SHOULDER_LEFT", "Lb"),
    ("xinput_button", "SHOULDER_RIGHT", "Rb"),
    ("xinput_button", "START", "Menu"),
    ("xinput_button", "SELECT", "View"),
    ("xinput_button", "JOYSTICK_LEFT", "L3"),
    ("xinput_button", "JOYSTICK_RIGHT", "R3"),
    ("xinput_button", "DPAD_UP", "DpadUp"),
    ("xinput_button", "DPAD_DOWN", "DpadDown"),
    ("xinput_button", "DPAD_LEFT", "DpadLeft"),
    ("xinput_button", "DPAD_RIGHT", "DpadRight"),
    ("xinput_button", "TRIGGER_LEFT", "LeftTriggerClick"),
    ("xinput_button", "TRIGGER_RIGHT", "RightTriggerClick"),
    ("mouse_button", "LEFT", "Mouse:Left"),
    ("mouse_button", "RIGHT", "Mouse:Right"),
    ("mouse_button", "MIDDLE", "Mouse:Middle"),
    ("mouse_button", "BACK", "Mouse:Back"),
    ("mouse_button", "FORWARD", "Mouse:Forward"),
    ("mouse_wheel", "SCROLL_UP", "Mouse:WheelUp"),
    ("mouse_wheel", "SCROLL_DOWN", "Mouse:WheelDown"),
];

/// The third column of the row whose first two match `a` and `b` (letter case ignored).
fn lookup(table: &[(&str, &str, &'static str)], a: &str, b: &str) -> Option<&'static str> {
    table.iter().find(|(x, y, _)| a.eq_ignore_ascii_case(x) && b.eq_ignore_ascii_case(y)).map(|row| row.2)
}

/// Our button for a Steam input name on a given source ("switch", "dpad", "left_trigger" ...).
pub fn button_for(source: &str, input: &str) -> Option<&'static str> {
    lookup(BUTTONS, source, input)
}

fn source_name(source: &str) -> &'static str {
    match source {
        "button_diamond" => "face buttons",
        "switch" => "buttons",
        "dpad" => "D-pad",
        "joystick" => "left stick",
        "right_joystick" => "right stick",
        "left_trackpad" => "left pad",
        "right_trackpad" => "right pad",
        "left_trigger" => "left trigger",
        "right_trigger" => "right trigger",
        "gyro" => "gyro",
        _ => "other control",
    }
}

/// Steam's `key_press` names to browser key codes.
pub fn key_code(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_uppercase();
    if n.len() == 1 {
        let c = n.chars().next()?;
        if c.is_ascii_uppercase() {
            return Some(format!("Key{c}"));
        }
        if c.is_ascii_digit() {
            return Some(format!("Digit{c}"));
        }
    }
    if let Some(num) = n.strip_prefix('F').and_then(|d| d.parse::<u8>().ok())
        && (1..=24).contains(&num) {
            return Some(format!("F{num}"));
        }
    if let Some(d) = n.strip_prefix("KEYPAD_")
        && d.len() == 1 && d.as_bytes()[0].is_ascii_digit() {
            return Some(format!("Numpad{d}"));
        }
    let code = match n.as_str() {
        "SPACE" => "Space",
        "TAB" => "Tab",
        "ESCAPE" | "ESC" => "Escape",
        "RETURN" | "ENTER" => "Enter",
        "BACKSPACE" => "Backspace",
        "DELETE" => "Delete",
        "INSERT" => "Insert",
        "HOME" => "Home",
        "END" => "End",
        "PAGE_UP" => "PageUp",
        "PAGE_DOWN" => "PageDown",
        "UP_ARROW" => "ArrowUp",
        "DOWN_ARROW" => "ArrowDown",
        "LEFT_ARROW" => "ArrowLeft",
        "RIGHT_ARROW" => "ArrowRight",
        "LEFT_SHIFT" => "ShiftLeft",
        "RIGHT_SHIFT" => "ShiftRight",
        "LEFT_CONTROL" | "LEFT_CTRL" => "ControlLeft",
        "RIGHT_CONTROL" | "RIGHT_CTRL" => "ControlRight",
        "LEFT_ALT" => "AltLeft",
        "RIGHT_ALT" => "AltRight",
        "LEFT_WINDOWS" | "LEFT_GUI" => "MetaLeft",
        "RIGHT_WINDOWS" | "RIGHT_GUI" => "MetaRight",
        "CAPSLOCK" | "CAPS_LOCK" => "CapsLock",
        "SCROLLLOCK" | "SCROLL_LOCK" => "ScrollLock",
        "PRINTSCREEN" | "PRINT_SCREEN" => "PrintScreen",
        "DASH" | "MINUS" => "Minus",
        "EQUALS" | "EQUAL" => "Equal",
        "LEFT_BRACKET" => "BracketLeft",
        "RIGHT_BRACKET" => "BracketRight",
        "BACK_SLASH" | "BACKSLASH" => "Backslash",
        "FORWARD_SLASH" | "SLASH" => "Slash",
        "SEMICOLON" | "SEMI_COLON" => "Semicolon",
        "SINGLE_QUOTE" | "QUOTE" => "Quote",
        "BACK_TICK" | "GRAVE" | "TILDE" => "Backquote",
        "COMMA" => "Comma",
        "PERIOD" => "Period",
        "VOLUME_UP" => "AudioVolumeUp",
        "VOLUME_DOWN" => "AudioVolumeDown",
        "VOLUME_MUTE" | "MUTE" => "AudioVolumeMute",
        "MEDIA_NEXT" | "NEXT_TRACK" => "MediaTrackNext",
        "MEDIA_PREV" | "PREVIOUS_TRACK" => "MediaTrackPrevious",
        "MEDIA_PLAY_PAUSE" | "PLAY_PAUSE" => "MediaPlayPause",
        "MEDIA_STOP" => "MediaStop",
        _ => return None,
    };
    Some(code.to_owned())
}

/// One Steam binding string ("key_press W, , ") as one of our targets.
/// `Ok(None)` = deliberately empty; `Err(reason)` = can't be imported.
pub fn target_for(binding: &str) -> Result<Option<String>, String> {
    let first = action_of(binding);
    let (kind, arg) = first.split_once(char::is_whitespace).map(|(k, a)| (k, a.trim())).unwrap_or((first, ""));
    if let Some(to) = lookup(TARGETS, kind, arg) {
        return Ok(Some(to.to_owned()));
    }
    let (kind, arg_u) = (kind.to_ascii_lowercase(), arg.to_ascii_uppercase());
    match kind.as_str() {
        "" => Ok(None),
        "xinput_button" => Err(format!("the gamepad button \"{arg_u}\" has no match here")),
        "mouse_button" => Err(format!("the mouse button \"{arg_u}\" is not supported")),
        "mouse_wheel" => Err(format!("the wheel action \"{arg_u}\" is not supported")),
        "key_press" => key_code(arg)
            .map(|c| Some(format!("Key:{c}")))
            .ok_or_else(|| format!("the key \"{arg}\" is not supported")),
        "controller_action" => {
            if arg.eq_ignore_ascii_case("empty_binding") {
                Ok(None)
            } else {
                Err("it runs a Steam action (like a screenshot or the on-screen keyboard), which the Studio can't do".into())
            }
        }
        "game_action" => Err("it is an action set binding that depends on the game's own actions".into()),
        "mouse_position" => Err("it moves the mouse, which isn't a button remap".into()),
        other => Err(format!("\"{other}\" bindings are not supported")),
    }
}

fn pretty_activator(a: &str) -> String {
    a.to_ascii_lowercase().replace('_', " ")
}

/// The action part of a binding string. The comma-separated fields after it are its label and icon.
fn action_of(binding: &str) -> &str {
    binding.split(',').next().unwrap_or("").trim()
}

fn has_binding_in(activator: &Value) -> bool {
    activator
        .get("bindings")
        .map(|b| b.all("binding").any(|v| v.as_str().is_some_and(|s| !s.trim().is_empty() && !s.contains("empty_binding"))))
        .unwrap_or(false)
}

fn has_binding(input: &Value) -> bool {
    input.get("activators").map(|a| a.pairs().iter().any(|(_, v)| has_binding_in(v))).unwrap_or(false)
}

/// Converts a parsed layout file.
pub fn convert(root: &Value) -> Result<Preview, String> {
    let cm = root.get("controller_mappings").ok_or("this file is not a Steam controller layout")?;
    let mut pv = Preview {
        name: title_of(cm).unwrap_or_default(),
        controller_type: cm.str_of("controller_type").unwrap_or("").to_owned(),
        ..Default::default()
    };
    if !matches!(pv.controller_type.as_str(), "controller_triton" | "") {
        pv.warning = Some(format!(
            "This layout was made for another controller ({}). Buttons are matched by name, and back buttons by upper and lower, so check the result.",
            pv.controller_type.trim_start_matches("controller_")
        ));
    }

    // Which group drives which source: the first preset (id 0 if present) is the default set.
    let presets: Vec<&Value> = cm.all("preset").collect();
    let Some(&preset) = presets.iter().find(|p| p.str_of("id") == Some("0")).or(presets.first()) else {
        return Err("this layout has no button presets to read".into());
    };
    for p in &presets {
        if !std::ptr::eq(*p, preset) {
            pv.skip(format!("Action set \"{}\"", p.str_of("name").unwrap_or("?")), "only the first set of bindings is imported; the Studio has no action sets");
        }
    }
    if cm.get("action_layers").is_some_and(|l| !l.pairs().is_empty()) {
        pv.skip("Action layers", "layers that stack on top of the main set are not imported");
    }

    let groups: Vec<&Value> = cm.all("group").collect();
    let mut seen_sources: Vec<String> = Vec::new();
    let mut taken: Vec<&'static str> = Vec::new(); // our buttons already assigned

    for (gid, state) in preset.get("group_source_bindings").map(Value::pairs).unwrap_or(&[]) {
        let Some(state) = state.as_str() else { continue };
        let mut words = state.split_whitespace();
        let (Some(source), Some(active)) = (words.next(), words.next()) else { continue };
        let extra = words.next();
        let source = source.to_ascii_lowercase();
        if !active.eq_ignore_ascii_case("active") {
            continue;
        }
        let Some(group) = groups.iter().find(|g| g.str_of("id") == Some(gid.as_str())) else { continue };
        let mode = group.str_of("mode").unwrap_or("").to_ascii_lowercase();
        let sname = source_name(&source);
        if extra.is_some_and(|e| e.eq_ignore_ascii_case("modeshift")) {
            pv.skip(format!("Mode shift on the {sname}"), "mode shifts (a button that changes other bindings while held) are not supported");
            continue;
        }
        if seen_sources.contains(&source) {
            pv.skip(format!("A second group on the {sname}"), "only one group per control is imported");
            continue;
        }
        seen_sources.push(source.clone());

        if source == "gyro" {
            if mode != "disabled" {
                pv.skip("Gyro", "gyro settings are not imported (use the Gyro tab)");
            }
            continue;
        }
        // Movement modes are not button remaps. The plain stick/trigger modes stay silent.
        match mode.as_str() {
            "four_buttons" | "dpad" | "switches" | "trigger" | "single_button" | "disabled" | "joystick_move" => {}
            other => pv.skip(format!("The {sname} ({other})"), match other {
                "absolute_mouse" | "relative_mouse" | "joystick_mouse" | "mouse_joystick" | "scrollwheel" => {
                    "mouse and scroll output from a pad or stick is not imported; only its click is"
                }
                "flickstick" | "joystick_camera" => "stick camera modes are not imported; only its click is",
                "radial_menu" | "touch_menu" | "hotbar_menu" | "mouse_region" => "menus and regions are not supported",
                _ => "this mode is not supported; only its click is imported",
            }),
        }
        let pad_dpad = mode == "dpad" && source != "dpad";
        if pad_dpad {
            pv.skip(format!("The {sname} as a D-pad"), "pad direction zones can't be bound to buttons here");
        }

        let Some(inputs) = group.get("inputs") else { continue };
        for (input, node) in inputs.pairs() {
            let Some(from) = button_for(&source, input) else {
                if !pad_dpad && has_binding(node) {
                    pv.skip(format!("{input} on the {sname}"), "no matching button on the 2026 controller");
                }
                continue;
            };
            let label = format!("{sname} {}", input.replace('_', " "));
            let Some(acts) = node.get("activators") else { continue };
            // Choose the activator that means "a normal press".
            const PREFER: [&str; 3] = ["full_press", "soft_press", "start_press"];
            let chosen = PREFER.iter().find_map(|p| {
                acts.pairs().iter().find(|(k, v)| k.eq_ignore_ascii_case(p) && has_binding_in(v))
            });
            for (k, v) in acts.pairs() {
                if has_binding_in(v) && chosen.map(|c| !std::ptr::eq(&c.1, v)).unwrap_or(true) {
                    pv.skip(format!("{label}, {}", pretty_activator(k)), "only a normal press is imported (not long press, double press, release or chords)");
                }
            }
            let Some((act_name, act)) = chosen else { continue };
            let mut used = false;
            for b in act.get("bindings").map(|b| b.all("binding")).into_iter().flatten() {
                let Some(text) = b.as_str() else { continue };
                let what = format!("{label}: {}", action_of(text));
                match target_for(text) {
                    Ok(None) => {}
                    Err(why) => pv.skip(what, &why),
                    Ok(Some(_)) if used => pv.skip(what, "a button can only do one thing here; the first binding was used"),
                    Ok(Some(to)) => {
                        used = true;
                        if taken.contains(&from) {
                            pv.skip(what, "that button was already bound earlier in the layout");
                        } else if to == from {
                            taken.push(from);
                            pv.unchanged += 1;
                        } else {
                            taken.push(from);
                            pv.mapped.push(Mapped {
                                from: from.to_owned(),
                                to,
                                source: format!("{label}, {}: {}", pretty_activator(act_name), action_of(text)),
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(pv)
}
