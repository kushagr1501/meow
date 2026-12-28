//! The text field of the bar, on the systems where Meow draws it itself.

/// What is typed, as a text with a caret. Places are in bytes.
#[derive(Default)]
pub struct Edit {
    pub text: String,
    pub at: usize,
    /// The other end of the selection.
    pub from: usize,
    /// The first line that shows.
    pub first: usize,
}

impl Edit {
    pub fn set(&mut self, t: &str) {
        *self = Edit { text: t.into(), at: t.len(), from: t.len(), first: 0 };
    }

    pub fn chosen(&self) -> (usize, usize) {
        (self.at.min(self.from), self.at.max(self.from))
    }

    pub fn insert(&mut self, t: &str) {
        let (a, b) = self.chosen();
        let room = 3000usize.saturating_sub(self.text.chars().count() - self.text[a..b].chars().count());
        let t: String = t.chars().filter(|c| !c.is_control() || *c == '\n').take(room).collect();
        self.text.replace_range(a..b, &t);
        (self.at, self.from) = (a + t.len(), a + t.len());
    }

    pub fn step(&self, forward: bool, word: bool) -> usize {
        let one = |i: usize| if forward { self.text[i..].chars().next().map_or(i, |c| i + c.len_utf8()) } else { self.text[..i].chars().next_back().map_or(i, |c| i - c.len_utf8()) };
        let mut i = one(self.at);
        // Words end where a space begins.
        let edge = |i: usize| {
            let (l, r) = (self.text[..i].chars().next_back(), self.text[i..].chars().next());
            l.is_none_or(char::is_whitespace) && r.is_some_and(|c| !c.is_whitespace())
        };
        while word && i > 0 && i < self.text.len() && !edge(i) {
            i = one(i);
        }
        i
    }

    pub fn go(&mut self, to: usize, select: bool) {
        self.at = to;
        if !select {
            self.from = to;
        }
    }

    pub fn erase(&mut self, forward: bool, word: bool) {
        if self.at == self.from {
            self.from = self.step(forward, word);
        }
        self.insert("");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_like_any_field() {
        let mut e = Edit::default();
        e.insert("open café now");
        e.erase(false, true);
        assert_eq!((e.text.as_str(), e.at), ("open café ", 11));
        let to = e.step(false, true);
        e.go(to, true);
        assert_eq!(e.chosen(), (5, 11));
        e.insert("₹5");
        assert_eq!((e.text.as_str(), e.at), ("open ₹5", 9));
        e.go(0, false);
        e.erase(true, false);
        assert_eq!(e.text, "pen ₹5");
    }
}
