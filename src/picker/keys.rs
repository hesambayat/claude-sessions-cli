//! The picker's keys, as what they ask for. Pure, so the key map is tested.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

#[derive(Debug, PartialEq)]
pub enum Action {
    Quit,
    Move(isize),
    Open,
    Fork,
    Type(char),
    /// Text pasted in one go (bracketed paste): never a key, so a pasted newline is not Enter.
    Paste(String),
    Erase,
    Clear,
    /// Copy the selected session's id.
    CopyId,
}

pub fn action(key: KeyEvent) -> Option<Action> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    Some(match key.code {
        KeyCode::Esc => Action::Quit,
        KeyCode::Char('c' | 'd') if ctrl => Action::Quit,
        KeyCode::Up => Action::Move(-1),
        KeyCode::Char('p') if ctrl => Action::Move(-1),
        KeyCode::Down => Action::Move(1),
        KeyCode::Char('n') if ctrl => Action::Move(1),
        KeyCode::Enter => Action::Open,
        KeyCode::Char('f') if ctrl => Action::Fork,
        KeyCode::Char('u') if ctrl => Action::Clear,
        KeyCode::Char('y') if ctrl => Action::CopyId,
        KeyCode::Backspace => Action::Erase,
        KeyCode::Char(c) if !ctrl => Action::Type(c),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Option<Action> {
        action(KeyEvent::new(code, modifiers))
    }

    #[test]
    fn keys_map_to_actions() {
        assert_eq!(key(KeyCode::Esc, KeyModifiers::NONE), Some(Action::Quit));
        assert_eq!(key(KeyCode::Char('c'), KeyModifiers::CONTROL), Some(Action::Quit));
        assert_eq!(key(KeyCode::Char('n'), KeyModifiers::CONTROL), Some(Action::Move(1)));
        assert_eq!(key(KeyCode::Char('f'), KeyModifiers::CONTROL), Some(Action::Fork));
        assert_eq!(key(KeyCode::Char('y'), KeyModifiers::CONTROL), Some(Action::CopyId));
        assert_eq!(key(KeyCode::Char('F'), KeyModifiers::SHIFT), Some(Action::Type('F')));
        assert_eq!(key(KeyCode::Char('x'), KeyModifiers::CONTROL), None);
        assert_eq!(key(KeyCode::F(1), KeyModifiers::NONE), None);
    }
}
