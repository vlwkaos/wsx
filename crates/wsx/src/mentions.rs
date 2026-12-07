//! The lists of the chat's message line, as the web's composer has them: `#` the project's tasks,
//! `@` the other open chats, `/` the owner's skills. ref: docs/web-client-tasks.md "Project screen"
use crate::chat_view::TaskRow;
use std::{cell::OnceCell, path::Path};

/// The most entries a list holds, as the web's.
const MOST: usize = 50;

/// One entry of a list: what it is called, a chat's agent, the words after it, and what a pick types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    /// Empty for what has no agent.
    pub lead: String,
    pub note: String,
    pub insert: String,
}

/// What the lists are read from.
#[derive(Default)]
pub struct Sources {
    pub tasks: Vec<TaskRow>,
    /// Each other open chat: its id, its shown name, its agent's and its project.
    pub chats: Vec<(String, String, String, String)>,
    /// Name and description, read when first asked for.
    skills: OnceCell<Vec<(String, String)>>,
}

/// The word being typed at byte `cursor` of `text` when it opens a list: its mark, the word
/// after it and where the mark is. The mark starts a word (the web's `wordQuery`).
pub fn typed(text: &str, cursor: usize) -> Option<(char, &str, usize)> {
    let before = text.get(..cursor)?;
    let start = before
        .char_indices()
        .rev()
        .find(|(_, char)| char.is_whitespace())
        .map_or(0, |(at, char)| at + char.len_utf8());
    let mut word = before[start..].chars();
    let mark = word.next()?;
    let query = word.as_str();
    let named = |char: char| {
        char.is_ascii_alphanumeric() || "_.-".contains(char) || (mark == '/' && char == ':')
    };
    ("#@/".contains(mark) && query.chars().all(named)).then_some((mark, query, start))
}

/// Those whose words start with `query`, then those that hold it.
fn within<'a, T>(items: &'a [T], query: &str, words: impl Fn(&T) -> String) -> Vec<&'a T> {
    let (mut starts, holds): (Vec<&T>, Vec<&T>) = items
        .iter()
        .filter(|item| words(item).to_lowercase().contains(query))
        .partition(|item| words(item).to_lowercase().starts_with(query));
    starts.extend(holds);
    starts.truncate(MOST);
    starts
}

impl Sources {
    /// Name and description of each of the owner's skills; `main` is the project's checkout.
    fn skills(&self, main: &Path) -> &[(String, String)] {
        self.skills.get_or_init(|| wsx_web::owner_skills(main))
    }

    /// The names alone, what a message's skill words are read against.
    pub fn skill_names(&self, main: &Path) -> Vec<String> {
        let skills = self.skills(main).iter();
        skills.map(|(name, _)| name.clone()).collect()
    }

    /// The list of `mark` for `query`; `main` is the project's checkout, for its skills.
    pub fn offers(&self, mark: char, query: &str, main: &Path) -> Vec<Offer> {
        let query = query.to_lowercase();
        match mark {
            // ^ A closed task is listed only when a word asks for it.
            '#' => self
                .tasks
                .iter()
                .filter(|task| {
                    (task.open || !query.is_empty())
                        && (task.id.to_string().starts_with(&query)
                            || task.title.to_lowercase().contains(&query))
                })
                .take(MOST)
                .map(|task| Offer {
                    name: format!("#{} {}", task.id, task.title),
                    lead: String::new(),
                    note: task.status.clone(),
                    insert: format!("#{} ", task.id),
                })
                .collect(),
            '@' => within(&self.chats, &query, |(id, shown, ..)| {
                format!("{id} {shown}")
            })
            .into_iter()
            .map(|(id, shown, lead, project)| Offer {
                name: shown.clone(),
                lead: lead.clone(),
                note: format!("@{id} · {project}"),
                insert: format!("@{id} "),
            })
            .collect(),
            _ => within(self.skills(main), &query, |(name, _)| name.clone())
                .into_iter()
                .map(|(name, description)| Offer {
                    name: format!("/{name}"),
                    lead: String::new(),
                    note: description.clone(),
                    insert: format!("/{name} "),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_that_starts_a_word_opens_its_list() {
        assert_eq!(typed("see #1", 6), Some(('#', "1", 4)));
        assert_eq!(typed("@pl", 3), Some(('@', "pl", 0)));
        assert_eq!(typed("run /owner:me", 13), Some(('/', "owner:me", 4)));
        assert_eq!(typed("a/b", 3), None, "a mark inside a word");
        assert_eq!(typed("#1 done", 7), None, "the word after it has none");
        assert_eq!(typed("see /tmp/x", 10), None, "a path is no skill");
        assert_eq!(typed("한글 #", 8), Some(('#', "", 7)));
    }

    #[test]
    fn the_skill_list_names_a_skill_with_no_prefix() {
        let sources = Sources::default();
        let skill = ("vet".to_string(), "Review".to_string());
        sources.skills.set(vec![skill]).expect("not read yet");
        let offers = sources.offers('/', "ve", Path::new("."));
        let shown: Vec<_> = offers.iter().map(|o| (&*o.name, &*o.insert)).collect();
        assert_eq!(shown, [("/vet", "/vet ")]);
    }
}
