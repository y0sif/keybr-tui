use std::borrow::Cow;
use std::collections::HashSet;

use super::dictionary::Dictionary;
use super::filter::{FocusRule, LetterFilter};
use super::language::Language;
use super::numbers::numbers_lesson;
use super::rng::SimpleRng;
use super::transition::TransitionTable;

/// Word generator using an order-4 Markov chain driven by the embedded
/// phonetic transition table.
///
/// Each next character is sampled from the distribution conditioned on
/// the previous three characters (with spaces as word boundaries).
pub struct WordGenerator {
    rng: SimpleRng,
    table: TransitionTable,
    /// The model's own word-start prefixes, picked from to seed a focused
    /// word (see `PrefixList`). Built once from `table`.
    prefixes: PrefixList,
    dictionary: Dictionary,
    /// When true, a lesson draws from a pool of real dictionary words
    /// that fit the filter, padded with phonetic words when too few do
    /// (see `natural_word_pool`). When false, every word is phonetic.
    /// Combination drills read the dictionary either way.
    natural_words: bool,
    /// Whose capitals and punctuation marks `decorate` uses.
    language: Language,
    /// Chance, 0.0 to 1.0, that `decorate` capitalises a word: keybr.com's
    /// "Add capital letters".
    capitals: f64,
    /// Chance, 0.0 to 1.0, that `decorate` adds a punctuation mark to a
    /// word: keybr.com's "Add punctuation characters".
    punctuation: f64,
    /// Whether blacklisted words are refused (`blacklist`). keybr.com's
    /// `Censor`, off by default here (see `Config::censor`).
    censor: bool,
    /// The language's blacklisted words, from `Language::blacklist`;
    /// empty when upstream has no list for it.
    blacklist: HashSet<String>,
}

const MAX_WORD_LEN: usize = 10;
const MIN_WORD_LEN: usize = 3;
const MAX_RETRIES: usize = 5;
const SPACE_BOOST_BASE: f64 = 1.3;

/// History length is `order - 1`. For the order-4 models this is 3.
const HISTORY_LEN: usize = 3;

/// The natural-words pool, as keybr.com's `GuidedLesson` builds it: at
/// most this many dictionary words, the most common that fit the filter
/// (its `.slice(0, 1000)`).
const POOL_MAX_WORDS: usize = 1000;
/// Phonetic words pad the pool up to this many when fewer real words fit.
const POOL_MIN_WORDS: usize = 15;
/// Only dictionary words this long or longer, in characters, are used.
/// keybr.com drops the shorter ones (`word.length > 2`) when it builds its
/// dictionary.
const POOL_MIN_WORD_LEN: usize = 3;
/// Phonetic draws the padding may spend per word it still has to add. A
/// draw that dead-ends is skipped, so this bounds the work when the
/// letters can barely make a word.
const POOL_PAD_DRAWS_PER_WORD: usize = 4;

impl Default for WordGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl WordGenerator {
    pub fn new() -> Self {
        Self::for_language(Language::English)
    }

    /// A generator drawing on `language`'s phonetic model and word list.
    pub fn for_language(language: Language) -> Self {
        let table = TransitionTable::for_language(language);
        let prefixes = PrefixList::build(&table);
        Self {
            rng: SimpleRng::new(),
            table,
            prefixes,
            dictionary: Dictionary::for_language(language),
            natural_words: true,
            language,
            capitals: 0.0,
            punctuation: 0.0,
            censor: false,
            blacklist: blacklist_words(language),
        }
    }

    #[cfg(test)]
    pub fn with_seed(seed: u32) -> Self {
        Self::with_seed_for(seed, Language::English)
    }

    #[cfg(test)]
    pub fn with_seed_for(seed: u32, language: Language) -> Self {
        let table = TransitionTable::for_language(language);
        let prefixes = PrefixList::build(&table);
        Self {
            rng: SimpleRng::with_seed(seed),
            table,
            prefixes,
            dictionary: Dictionary::for_language(language),
            natural_words: true,
            language,
            capitals: 0.0,
            punctuation: 0.0,
            censor: false,
            blacklist: blacklist_words(language),
        }
    }

    /// Toggle the real-dictionary-word blend on or off. When off, the
    /// generator emits purely phonetic order-4 output.
    pub fn set_natural_words(&mut self, on: bool) {
        self.natural_words = on;
    }

    /// Set the chance, 0.0 to 1.0, that a lesson word starts with a
    /// capital letter (see `decorate`). 0.0, the default, never does.
    pub fn set_capitals(&mut self, p: f64) {
        debug_assert!((0.0..=1.0).contains(&p), "capitals chance {p}");
        self.capitals = p;
    }

    /// Set the chance, 0.0 to 1.0, that a lesson word carries a
    /// punctuation mark (see `decorate`). 0.0, the default, never does.
    pub fn set_punctuation(&mut self, p: f64) {
        debug_assert!((0.0..=1.0).contains(&p), "punctuation chance {p}");
        self.punctuation = p;
    }

    /// Toggle keybr.com's offensive-word filter: its `Censor` wraps the
    /// phonetic model and refuses every word on `Language::blacklist`,
    /// so a refused word is drawn again. Off by default; real dictionary
    /// words are never refused, as upstream's wordlists are not filtered.
    pub fn set_censor(&mut self, on: bool) {
        self.censor = on;
    }

    fn is_censored(&self, word: &str) -> bool {
        self.censor && self.blacklist.contains(word)
    }

    /// Current natural-words setting.
    #[allow(dead_code)]
    pub fn natural_words(&self) -> bool {
        self.natural_words
    }

    /// Current offensive-word-filter setting.
    #[allow(dead_code)]
    pub fn censor(&self) -> bool {
        self.censor
    }

    /// Read-only view of the embedded dictionary.
    ///
    /// `App::available_patterns` asks it which combination drills can
    /// actually be filled under the unlocked alphabet, so the settings
    /// screen never offers a drill that would generate no words. Shared
    /// rather than rebuilt because constructing a `Dictionary` parses the
    /// whole embedded wordlist.
    pub fn dictionary(&self) -> &Dictionary {
        &self.dictionary
    }

    /// Generate a single word respecting the letter filter, for a fragment
    /// that has no natural-words pool to draw from (see
    /// `generate_fragment`).
    ///
    /// A pattern focus draws a real word from the dictionary, even with
    /// `natural_words` off, because that toggle is about real words in
    /// ordinary practice and a combination drill has nothing to drill
    /// without them. The phonetic model can target only one letter, so
    /// an empty drill draws an unfocused phonetic word instead.
    fn next_word(&mut self, filter: &LetterFilter) -> String {
        if !is_pattern_focus(filter) {
            return self.phonetic_next_word(filter);
        }

        if let Some(word) = self.dictionary.next_word(filter, &mut self.rng) {
            return word.to_string();
        }

        // Dropping the focus for this word beats the degenerate filler,
        // which for a pattern would spell "tiontiontion".
        let unfocused = LetterFilter {
            allowed: filter.allowed.clone(),
            focused: None,
        };
        self.phonetic_next_word(&unfocused)
    }

    /// The words a natural-words lesson draws from, built the way
    /// keybr.com's `GuidedLesson` builds them: the first
    /// `POOL_MAX_WORDS` dictionary words of at least `POOL_MIN_WORD_LEN`
    /// characters that fit the filter, most common first, then phonetic
    /// words up to `POOL_MIN_WORDS`.
    ///
    /// Padding can repeat words. We skip dead ends, allowing up to
    /// `POOL_PAD_DRAWS_PER_WORD` draws per missing word. Only an empty
    /// pool tries `ending_pool` and finally the repeated-letter filler.
    fn natural_word_pool(&mut self, filter: &LetterFilter) -> Vec<Cow<'static, str>> {
        // A `Key` focus outside the language's alphabet is no focus for
        // the padding either, as for `find`: planted in a phonetic word, a
        // space focus would split it in two.
        let filter = &LetterFilter {
            allowed: filter.allowed.clone(),
            focused: self.dictionary.enforceable_focus(filter),
        };
        let mut pool: Vec<Cow<'static, str>> = self
            .dictionary
            .find(filter, POOL_MIN_WORD_LEN, POOL_MAX_WORDS)
            .into_iter()
            .map(Cow::Borrowed)
            .collect();
        let mut draws = POOL_MIN_WORDS.saturating_sub(pool.len()) * POOL_PAD_DRAWS_PER_WORD;
        while pool.len() < POOL_MIN_WORDS && draws > 0 {
            draws -= 1;
            if let Some(word) = self.try_phonetic_word(filter) {
                pool.push(Cow::Owned(word));
            }
        }
        if pool.is_empty() {
            if let Some(endings) = self.ending_pool(filter) {
                return endings;
            }
            pool.push(Cow::Owned(filler_word(filter)));
        }
        pool
    }

    /// Start with `pick_prefix` for a focused key or a word boundary otherwise.
    /// Sample allowed letters by frequency until a space or `MAX_WORD_LEN`.
    /// After `MIN_WORD_LEN` letters, boost space by `1.3^word_length` as on
    /// keybr.com. Natural-words padding uses `try_phonetic_word` to skip filler.
    pub fn phonetic_next_word(&mut self, filter: &LetterFilter) -> String {
        self.try_phonetic_word(filter)
            .unwrap_or_else(|| filler_word(filter))
    }

    /// A phonetic word in up to `MAX_RETRIES` attempts, or `None` if every
    /// attempt dead-ends.
    fn try_phonetic_word(&mut self, filter: &LetterFilter) -> Option<String> {
        (0..MAX_RETRIES).find_map(|_| self.try_generate_word(filter))
    }

    fn try_generate_word(&mut self, filter: &LetterFilter) -> Option<String> {
        // Lengths are counted in characters, not bytes: Turkish letters
        // like 'ş' take two bytes in UTF-8.
        let mut word = String::with_capacity(MAX_WORD_LEN * 2);
        let mut word_len = 0usize;

        // Seed the word. Default history is three spaces
        // (a fresh word boundary).
        if let Some(FocusRule::Key(focused)) = filter.focused {
            word.push_str(&self.pick_prefix(filter, focused));
            word_len = word.chars().count();
        }
        let mut history = self.prefix_history(&word);

        // Extend the word using order-4 sampling.
        loop {
            if word_len >= MAX_WORD_LEN {
                break;
            }

            let choices = self.next_candidates(&history, filter, word_len);
            if choices.is_empty() {
                return None;
            }
            let c = self.weighted_sample(&choices);
            if c == ' ' {
                break;
            }
            word.push(c);
            word_len += 1;
            history.copy_within(1.., 0);
            history[HISTORY_LEN - 1] = self.table.char_to_idx(c).expect("model letter");
        }

        // Ensure the word satisfies the focus rule. A pattern can only get
        // here by luck, which is fine: the caller strips the focus before
        // using this path for one.
        if let Some(rule) = filter.focused {
            if !rule.matches(&word) {
                return None;
            }
        }

        if word_len < MIN_WORD_LEN {
            return None;
        }

        // keybr.com wraps its model in a `Censor` (censor.ts): a
        // blacklisted word never leaves the model, so here it counts as
        // one more dead end and the retry loop draws again.
        if self.is_censored(&word) {
            return None;
        }

        Some(word)
    }

    /// Like keybr.com's `retry()`, draw uniformly from the fitting prefixes
    /// on each attempt. With no match, start with the focused key alone.
    fn pick_prefix(&mut self, filter: &LetterFilter, focused: char) -> String {
        match self.prefixes.candidates(&self.table, filter, focused) {
            Some(candidates) => {
                candidates[self.rng.next_bounded(candidates.len() as u32) as usize].to_string()
            }
            None => focused.to_string(),
        }
    }

    fn prefix_history(&self, prefix: &str) -> [usize; HISTORY_LEN] {
        let mut history = [TransitionTable::SPACE; HISTORY_LEN];
        for c in prefix.chars() {
            if let Some(idx) = self.table.char_to_idx(c) {
                history.copy_within(1.., 0);
                history[HISTORY_LEN - 1] = idx;
            }
        }
        history
    }

    /// keybr.com keeps a partial word after five dead ends. When *every*
    /// start stalls immediately, that can leave just one letter to repeat.
    /// In that case, try the model's three-letter endings once per lesson.
    fn ending_pool(&self, filter: &LetterFilter) -> Option<Vec<Cow<'static, str>>> {
        let Some(FocusRule::Key(focus)) = filter.focused else {
            return None;
        };
        let focused = self.table.char_to_idx(focus)?;
        let fallback = focus.to_string();
        let starts = self
            .prefixes
            .candidates(&self.table, filter, focus)
            .unwrap_or_else(|| vec![fallback.as_str()]);
        for start in starts {
            let history = self.prefix_history(start);
            if !self
                .next_candidates(&history, filter, start.chars().count())
                .is_empty()
            {
                return None;
            }
        }

        let letters: Vec<_> = (1..self.table.alphabet_size())
            .filter(|&i| filter.is_allowed(self.table.idx_to_char(i)))
            .collect();
        let mut endings = Vec::new();
        for &a in &letters {
            for &b in &letters {
                for &c in &letters {
                    let history = [a, b, c];
                    if history.contains(&focused)
                        && self.table.segment(&history)[TransitionTable::SPACE] != 0
                    {
                        let word: String = history
                            .map(|i| self.table.idx_to_char(i))
                            .into_iter()
                            .collect();
                        if !self.is_censored(&word) {
                            endings.push(Cow::Owned(word));
                        }
                    }
                }
            }
        }
        (!endings.is_empty()).then_some(endings)
    }

    /// Allowed next letters and, for a long enough word, the word boundary.
    fn next_candidates(
        &self,
        history: &[usize; HISTORY_LEN],
        filter: &LetterFilter,
        word_len: usize,
    ) -> Vec<(char, u32)> {
        let seg = self.table.segment(history);

        // Build filtered candidates: (char, adjusted_frequency).
        let mut candidates: Vec<(char, u32)> = Vec::with_capacity(seg.len());

        for (i, &freq_val) in seg.iter().enumerate() {
            let freq = freq_val as u32;
            if freq == 0 {
                continue;
            }
            let c = self.table.idx_to_char(i);

            if c == ' ' {
                // If the word is too short, skip space.
                if word_len < MIN_WORD_LEN {
                    continue;
                }
                // Boost space frequency by 1.3^word_length.
                let boosted = (freq as f64 * SPACE_BOOST_BASE.powi(word_len as i32)) as u32;
                candidates.push((' ', boosted.max(1)));
            } else if filter.is_allowed(c) {
                candidates.push((c, freq));
            }
        }

        candidates
    }

    /// Weighted random sample from a list of (char, weight) pairs.
    fn weighted_sample(&mut self, weights: &[(char, u32)]) -> char {
        let total: u32 = weights.iter().map(|(_, w)| w).sum();
        if total == 0 {
            return weights[0].0;
        }
        let mut pick = self.rng.next_bounded(total);
        for &(c, w) in weights {
            if pick < w {
                return c;
            }
            pick -= w;
        }
        weights.last().unwrap().0
    }

    /// Generate a fragment of text (multiple unique words separated by spaces)
    /// targeting approximately `target_len` characters (counted as
    /// characters, so a Turkish fragment is as long as an English one).
    ///
    /// With `natural_words` on and no pattern focus, the fragment's words
    /// come from `natural_word_pool`, built once here, each a uniform pick
    /// from it as in keybr.com's `randomWords`. Phonetic lessons draw
    /// from `ending_pool` only when every start stalls. Other draws
    /// go through `next_word`.
    ///
    /// Duplicate words are rejected and redrawn, giving up after eleven
    /// tries so the loop always makes progress. A combination drill is
    /// offered from
    /// [`MIN_DRILL_WORDS`](crate::engine::filter::MIN_DRILL_WORDS) words
    /// up, so its pool runs dry partway through a long fragment and every
    /// remaining word costs eleven full dictionary scans to arrive at a
    /// word already used. Once a pattern draw has hit the bound, the pool
    /// is exhausted and repeating is the only way to fill the line, so
    /// rejection stops for the rest of the fragment.
    ///
    /// The bound is reachable on every branch, not only on drills.
    /// Measured at the default `fragment_length` of 100, the fresh
    /// profile's six-starter unfocused draw hits it, and so does `-TION`
    /// at nine unlocked letters. So `reject_duplicates = !pattern_focus`
    /// is not a claim that a `Key` focus or no focus never runs out of
    /// words. It is there so those two paths go on rejecting duplicates
    /// forever, exactly as they did before drills existed, and only a
    /// pattern focus is allowed to give up. Widening the scoping would
    /// silently change generated text for every letter-only user.
    ///
    /// Each word then goes through `decorate`, which may capitalise and
    /// punctuate it. The length counts the word as decorated, marks and
    /// both halves of a hyphenated pair included, as keybr.com does.
    pub fn generate_fragment(&mut self, filter: &LetterFilter, target_len: usize) -> String {
        let mut result = String::with_capacity(target_len * 2 + 20);
        let mut result_len = 0usize;
        let pattern_focus = is_pattern_focus(filter);
        let mut draws = FragmentDraws {
            filter,
            pool: if self.natural_words && !pattern_focus {
                Some(self.natural_word_pool(filter))
            } else {
                self.ending_pool(filter)
            },
            pattern_focus,
            seen: HashSet::new(),
            stuck_counter: 0,
            reject_duplicates: true,
        };

        while result_len < target_len {
            let word = self.draw_word(&mut draws);
            let word = self.decorate(word, &mut draws);

            if !result.is_empty() {
                result.push(' ');
                result_len += 1;
            }
            result_len += word.chars().count();
            result.push_str(&word);
        }

        result
    }

    /// The next word of a fragment, undecorated: a uniform pick from the
    /// pool, or `next_word` without one, drawn again while it repeats a
    /// word already drawn for the fragment (see `generate_fragment`).
    fn draw_word(&mut self, draws: &mut FragmentDraws<'_>) -> String {
        loop {
            let word = match &draws.pool {
                Some(pool) => pool[self.rng.next_bounded(pool.len() as u32) as usize].to_string(),
                None => self.next_word(draws.filter),
            };

            // Try to avoid duplicates, but don't loop forever.
            if draws.reject_duplicates && draws.seen.contains(&word) {
                draws.stuck_counter += 1;
                if draws.stuck_counter > 10 {
                    draws.stuck_counter = 0;
                    // A small drill pool has nothing new left to offer.
                    draws.reject_duplicates = !draws.pattern_focus;
                } else {
                    continue;
                }
            }

            draws.seen.insert(word.clone());
            return word;
        }
    }

    /// Capitalise and punctuate a fragment word as keybr.com's
    /// `mangledWords` (packages/keybr-lesson/lib/text/words.ts) does.
    /// With chance `capitals` the word gets a capital first letter
    /// (`Language::capital_case`). Then, with chance `punctuation`, it
    /// gets one mark, picked by weight from `Language::punctuators`:
    /// quotes wrap the word, `-` joins it to the next word drawn (which is
    /// neither capitalised nor punctuated), and any other mark follows it.
    ///
    /// The random draws come in that order: capital, punctuation, the
    /// mark, then the joined word's own. A chance of 0.0 draws nothing, as
    /// keybr.com's `> 0 &&` guards do, so with both at 0.0 a seed gives
    /// the same text as with no decoration.
    fn decorate(&mut self, mut word: String, draws: &mut FragmentDraws<'_>) -> String {
        if self.capitals > 0.0 && self.capitals >= self.rng.next_f64() {
            word = self.language.capital_case(&word);
        }
        if self.punctuation > 0.0 && self.punctuation >= self.rng.next_f64() {
            word = match self.pick_punctuator() {
                quote @ ('"' | '\'') => format!("{quote}{word}{quote}"),
                '-' => format!("{word}-{}", self.draw_word(draws)),
                mark => format!("{word}{mark}"),
            };
        }
        word
    }

    /// One of the language's punctuators, picked by weight with one draw
    /// (`SimpleRng::weighted_pick`).
    fn pick_punctuator(&mut self) -> char {
        self.rng
            .weighted_pick(self.language.punctuators())
            .unwrap_or(',')
    }

    /// One Numbers lesson's text (see `numbers`), drawn from this
    /// generator's PRNG like every other lesson.
    pub fn generate_numbers(&mut self) -> String {
        numbers_lesson(&mut self.rng)
    }
}

/// The model's own word-start prefixes: keybr.com's `PrefixList`
/// (`packages/keybr-phonetic-model/lib/phoneticmodel.ts`).
///
/// Walk all non-zero letter transitions from a word boundary up to
/// `MIN_WORD_LEN` letters. As in upstream's `new Set(word)` loop, store
/// each prefix under its last letter once per distinct letter it contains.
/// A uniform draw thus gives "abc" three entries and "cbc" two.
struct PrefixList {
    /// Bucket per alphabet index: every prefix ending in that letter.
    by_last_char: Vec<Vec<Box<str>>>,
}

impl PrefixList {
    /// Walk `table` the way upstream's constructor walks it.
    fn build(table: &TransitionTable) -> Self {
        let mut by_last_char = vec![Vec::new(); table.alphabet_size()];
        Self::walk(
            table,
            &[TransitionTable::SPACE; HISTORY_LEN],
            &mut String::new(),
            &mut by_last_char,
        );
        Self { by_last_char }
    }

    /// One level of the walk: `history` holds the last `HISTORY_LEN`
    /// letters of `word` (space-padded at a word start).
    fn walk(
        table: &TransitionTable,
        history: &[usize; HISTORY_LEN],
        word: &mut String,
        by_last_char: &mut [Vec<Box<str>>],
    ) {
        for (i, &freq) in table.segment(history).iter().enumerate() {
            if freq == 0 || i == TransitionTable::SPACE {
                continue;
            }
            let c = table.idx_to_char(i);
            // Upstream's duplicate count: one entry per distinct letter.
            let distinct = word
                .chars()
                .filter(|&other| other != c)
                .collect::<HashSet<char>>()
                .len()
                + 1;
            word.push(c);
            by_last_char[i].extend(std::iter::repeat_with(|| word.as_str().into()).take(distinct));
            if word.chars().count() < MIN_WORD_LEN {
                let mut next = *history;
                next.copy_within(1.., 0);
                next[HISTORY_LEN - 1] = i;
                Self::walk(table, &next, word, by_last_char);
            }
            word.pop();
        }
    }

    /// keybr.com's `findPrefixes`: the prefixes ending in `focused` whose
    /// letters all pass `filter`, or `None` when none fit (and no model
    /// prefix can seed the word at all).
    fn candidates<'a>(
        &'a self,
        table: &TransitionTable,
        filter: &LetterFilter,
        focused: char,
    ) -> Option<Vec<&'a str>> {
        let bucket = &self.by_last_char[table.char_to_idx(focused)?];
        let fitting: Vec<&str> = bucket
            .iter()
            .map(Box::<str>::as_ref)
            .filter(|prefix| prefix.chars().all(|c| filter.is_allowed(c)))
            .collect();
        (!fitting.is_empty()).then_some(fitting)
    }
}

/// The state of one `generate_fragment` call's word draws: the pool its
/// words come from, if any, and its duplicate rejection.
struct FragmentDraws<'a> {
    filter: &'a LetterFilter,
    /// Dictionary words with padding, or model endings for a stuck lesson.
    pool: Option<Vec<Cow<'static, str>>>,
    pattern_focus: bool,
    /// Every word drawn so far, undecorated.
    seen: HashSet<String>,
    /// Duplicates drawn since the last time the bound was hit.
    stuck_counter: u32,
    reject_duplicates: bool,
}

/// The language's blacklisted words as a set, one per line of
/// `Language::blacklist` (empty for the languages upstream has no list
/// for). Parsed once per generator, next to the dictionary.
fn blacklist_words(language: Language) -> HashSet<String> {
    language
        .blacklist()
        .lines()
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// The degenerate word for when the phonetic model cannot finish one: the
/// focused key or first allowed key repeated.
fn filler_word(filter: &LetterFilter) -> String {
    // Only a `Key` focus has a character worth repeating here; a pattern
    // reaches this path only when called directly, and repeating it would
    // spell nonsense.
    let c = match filter.focused {
        Some(FocusRule::Key(c)) => c,
        _ => *filter.allowed.iter().next().unwrap_or(&'e'),
    };
    std::iter::repeat_n(c, MIN_WORD_LEN).collect()
}

/// True if `filter` drills a combination pattern rather than one letter.
fn is_pattern_focus(filter: &LetterFilter) -> bool {
    matches!(
        filter.focused,
        Some(FocusRule::Contains(_) | FocusRule::Suffix(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_filter(keys: &[char]) -> LetterFilter {
        LetterFilter::new(keys, None)
    }

    fn make_filter_focused(keys: &[char], focused: char) -> LetterFilter {
        LetterFilter::new(keys, Some(FocusRule::Key(focused)))
    }

    fn make_filter_rule(keys: &[char], rule: FocusRule) -> LetterFilter {
        LetterFilter::new(keys, Some(rule))
    }

    #[test]
    fn generated_text_only_contains_allowed_letters_and_spaces() {
        let keys = vec!['e', 't', 'a', 'o', 'i', 'n'];
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        let text = gen.generate_fragment(&filter, 100);

        for ch in text.chars() {
            assert!(
                ch == ' ' || keys.contains(&ch),
                "unexpected character '{}' in generated text: {}",
                ch,
                text
            );
        }
    }

    /// Check list sizes and sample entries against keybr.com's data.
    #[test]
    fn embedded_blacklists_are_keybr_coms() {
        let counts: [(Language, usize); 10] = [
            (Language::German, 209),
            (Language::English, 525),
            (Language::Spanish, 256),
            (Language::French, 303),
            (Language::Italian, 215),
            (Language::Dutch, 206),
            (Language::Portuguese, 76),
            (Language::Russian, 7),
            (Language::Swedish, 104),
            (Language::Ukrainian, 6),
        ];
        for (language, count) in counts {
            let words = language.blacklist().lines().filter(|w| !w.is_empty());
            assert_eq!(words.count(), count, "{language:?}");
        }
        // keybr.com ships no list for any other language, British English
        // included, and none for Turkish: those rows embed the empty string.
        for &language in Language::ALL {
            if !counts.iter().any(|(listed, _)| *listed == language) {
                assert!(language.blacklist().is_empty(), "{language:?}");
            }
        }
        // Words survive the unscrambling, in the language's own letters.
        let en: HashSet<&str> = Language::English.blacklist().lines().collect();
        assert!(en.contains("fuck") && en.contains("arse"), "{en:?}");
        let ru: HashSet<&str> = Language::Russian.blacklist().lines().collect();
        assert!(ru.contains("хуй"), "{ru:?}");
    }

    #[test]
    fn censor_redraws_a_blacklisted_phonetic_word() {
        // This seed draws a listed word followed by an allowed one.
        let filter = make_filter(Language::English.letters());
        let mut plain = WordGenerator::with_seed(14_933);
        assert_eq!(plain.phonetic_next_word(&filter), "screw");
        assert_eq!(plain.phonetic_next_word(&filter), "what");

        let mut censored = WordGenerator::with_seed(14_933);
        censored.set_censor(true);
        assert_eq!(censored.phonetic_next_word(&filter), "what");
    }

    #[test]
    fn censor_keeps_blacklisted_dictionary_words() {
        // With W in focus, "screw" is among the first thousand real words.
        let filter = make_filter_focused(Language::English.letters(), 'w');
        let mut gen = WordGenerator::with_seed(9);
        let pool = gen.natural_word_pool(&filter);
        assert!(pool.iter().any(|word| word == "screw"));
        gen.set_censor(true);
        assert_eq!(gen.natural_word_pool(&filter), pool);
    }

    #[test]
    fn generated_text_is_long_enough() {
        let keys = vec!['e', 't', 'a', 'o', 'i', 'n'];
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        let text = gen.generate_fragment(&filter, 55);
        assert!(text.len() >= 55, "text too short: {} chars", text.len());
    }

    #[test]
    fn generated_text_contains_spaces() {
        let keys = vec!['e', 't', 'a', 'o', 'i', 'n'];
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        let text = gen.generate_fragment(&filter, 100);
        assert!(
            text.contains(' '),
            "generated text should contain spaces between words"
        );
    }

    #[test]
    fn focused_key_appears_in_every_word() {
        let keys = vec!['e', 't', 'a', 'o', 'i', 'n', 's'];
        let filter = make_filter_focused(&keys, 's');
        let mut gen = WordGenerator::with_seed(42);
        let text = gen.generate_fragment(&filter, 100);

        for word in text.split_whitespace() {
            assert!(
                word.contains('s'),
                "focused key 's' missing from word '{}' in: {}",
                word,
                text
            );
        }
    }

    #[test]
    fn words_are_at_least_3_chars() {
        // This constraint is a property of the phonetic order-4 model
        // (MIN_WORD_LEN = 3), not of real English (which includes "to",
        // "of", etc.). Disable the dictionary blend for this check.
        let keys = vec!['e', 't', 'a', 'o', 'i', 'n'];
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        gen.set_natural_words(false);
        let text = gen.generate_fragment(&filter, 100);

        for word in text.split_whitespace() {
            assert!(
                word.len() >= 3,
                "word '{}' is shorter than 3 chars in: {}",
                word,
                text
            );
        }
    }

    #[test]
    fn words_are_at_most_10_chars() {
        // Same caveat: this is a phonetic-engine constraint.
        let keys = vec!['e', 't', 'a', 'o', 'i', 'n', 's', 'r', 'h', 'l'];
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        gen.set_natural_words(false);
        let text = gen.generate_fragment(&filter, 200);

        for word in text.split_whitespace() {
            assert!(
                word.len() <= 10,
                "word '{}' exceeds 10 chars in: {}",
                word,
                text
            );
        }
    }

    #[test]
    fn generated_text_with_two_keys() {
        let keys = vec!['e', 't'];
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        let text = gen.generate_fragment(&filter, 55);
        for ch in text.chars() {
            assert!(
                ch == ' ' || ch == 'e' || ch == 't',
                "unexpected character '{}' with two active keys",
                ch
            );
        }
    }

    #[test]
    fn a_lesson_nothing_fits_still_has_words_to_type() {
        // 'q' and 'z' together can't produce any real English word, and
        // the phonetic model cannot finish one either. With natural-words
        // on (default), the lesson must still be made of non-empty words
        // that respect the focused-key constraint.
        let keys = vec!['q', 'z'];
        let filter = make_filter_focused(&keys, 'q');
        let mut gen = WordGenerator::with_seed(123);
        assert!(gen.natural_words(), "natural_words should default to on");

        // Neither the dictionary nor the padding contributes, so the
        // whole pool is the degenerate filler.
        let text = gen.generate_fragment(&filter, 30);
        for w in text.split(' ') {
            assert!(!w.is_empty(), "generator should never return empty");
            assert!(w.contains('q'), "focused 'q' missing from '{w}'");
            for c in w.chars() {
                assert!(keys.contains(&c), "disallowed char '{c}' in '{w}'");
            }
        }
    }

    #[test]
    fn stuck_focused_lessons_draw_varied_endings_from_the_model() {
        for (lang, count, focus, natural) in [
            (Language::Belarusian, 7, 'о', true),
            (Language::Belarusian, 6, 'ы', true),
            (Language::Polish, 7, 'y', false),
        ] {
            let filter = make_filter_focused(&unlocked(lang, count), focus);
            let mut gen = WordGenerator::with_seed_for(42, lang);
            gen.set_natural_words(natural);
            let text = gen.generate_fragment(&filter, 100);
            let words: HashSet<_> = text.split_whitespace().collect();
            assert!(words.len() > 1, "{lang:?} '{focus}': {text}");
            // Neither language ships a list. Block one observed ending
            // to exercise the fallback independently of the usual draws.
            let blocked = text.split_whitespace().next().unwrap_or_default();
            gen.blacklist.insert(blocked.to_string());
            gen.set_censor(true);
            assert!(
                gen.ending_pool(&filter)
                    .is_some_and(|pool| pool.iter().all(|w| w != blocked)),
                "{lang:?} '{focus}': {blocked}"
            );
            for word in words {
                assert!(word.contains(focus), "{lang:?} '{focus}': {word}");
                let indices: Vec<_> = word
                    .chars()
                    .map(|c| {
                        assert!(filter.is_allowed(c), "{lang:?} '{focus}': {word}");
                        gen.table
                            .char_to_idx(c)
                            .unwrap_or_else(|| panic!("{lang:?} '{focus}': {word}"))
                    })
                    .collect();
                assert_eq!(indices.len(), 3, "{lang:?} '{focus}': {word}");
                assert_ne!(
                    gen.table.segment(&indices)[TransitionTable::SPACE],
                    0,
                    "{lang:?} '{focus}': {word}"
                );
            }
        }
    }

    #[test]
    fn natural_words_toggle_disables_dictionary() {
        let keys: Vec<char> = ('a'..='z').collect();
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        gen.set_natural_words(false);
        assert!(!gen.natural_words());
        // With the dictionary disabled, this exercises only the phonetic
        // path, which spells words the word list does not have. With it
        // on, every word here would be in the list.
        let text = gen.generate_fragment(&filter, 200);
        assert!(!text.is_empty());
        let words: std::collections::HashSet<&str> = Language::English.wordlist().lines().collect();
        assert!(
            text.split_whitespace().any(|w| !words.contains(w)),
            "every word is a dictionary word: {text:?}"
        );
    }

    #[test]
    fn pattern_focus_draws_from_the_dictionary() {
        let keys: Vec<char> = ('a'..='z').collect();
        let filter = make_filter_rule(&keys, FocusRule::Contains("cr"));
        let mut gen = WordGenerator::with_seed(42);

        for _ in 0..20 {
            let w = gen.next_word(&filter);
            assert!(w.contains("cr"), "'cr' missing from '{w}'");
        }
    }

    #[test]
    fn pattern_focus_ignores_the_natural_words_toggle() {
        // A combination drill is meaningless without real words, so the
        // dictionary is consulted even with the blend switched off.
        let keys: Vec<char> = ('a'..='z').collect();
        let filter = make_filter_rule(&keys, FocusRule::Suffix("tion"));
        let mut gen = WordGenerator::with_seed(42);
        gen.set_natural_words(false);

        for _ in 0..20 {
            let w = gen.next_word(&filter);
            assert!(w.ends_with("tion"), "'{w}' does not end in 'tion'");
        }
    }

    /// The nine-letter alphabet (`UNLOCK_ORDER[..9]`) at which `-TION`
    /// has exactly eight matching words, the smallest pool
    /// `MIN_DRILL_WORDS` lets a drill be offered with. The fragment tests
    /// below drill this rather than a comfortable full-alphabet pattern,
    /// because a pool this size is what makes `generate_fragment` reach
    /// its duplicate-rejection bound and stop rejecting.
    const TINY_POOL_KEYS: [char; 9] = ['e', 'n', 'i', 'a', 'r', 'l', 't', 'o', 's'];

    /// Longest run of one word repeated back to back, which is what a
    /// drill that has given up on duplicate rejection risks reading like.
    fn longest_repeat_run(words: &[&str]) -> usize {
        let mut best = 0;
        let mut run = 0;
        let mut prev = "";
        for w in words {
            if *w == prev {
                run += 1;
            } else {
                run = 1;
                prev = w;
            }
            best = best.max(run);
        }
        best
    }

    #[test]
    fn the_tiny_drill_pool_is_still_eight_words() {
        // Guards the two fragment tests below. If the wordlist ever grows
        // a ninth "-tion" word spellable from these letters, they quietly
        // stop exercising a pool that runs dry, and the retry bound goes
        // back to having no coverage at all.
        let allowed: std::collections::HashSet<char> = TINY_POOL_KEYS.iter().copied().collect();
        let rule = FocusRule::Suffix("tion");
        let gen = WordGenerator::with_seed(1);
        let dict = gen.dictionary();
        assert!(
            dict.has_enough_matches(&rule, &allowed, 8),
            "-tion should have eight words here",
        );
        assert!(
            !dict.has_enough_matches(&rule, &allowed, 9),
            "-tion should have no more than eight words here",
        );
    }

    #[test]
    fn pattern_focus_fills_a_long_fragment_from_a_tiny_pool() {
        // 500 is the top of the fragment_length range the settings screen
        // allows, and eight words cannot fill it without repeating, so
        // this is the draw that hits the retry bound and switches
        // duplicate rejection off for the rest of the line. What must
        // hold afterwards: the fragment still reaches its target, is
        // never short, and every word still drills the pattern.
        let rule = FocusRule::Suffix("tion");
        let filter = make_filter_rule(&TINY_POOL_KEYS, rule);

        for seed in [1u32, 42, 7777] {
            let mut gen = WordGenerator::with_seed(seed);
            let text = gen.generate_fragment(&filter, 500);
            assert!(
                text.len() >= 500,
                "seed {seed}: fragment stopped at {} chars",
                text.len()
            );

            let words: Vec<&str> = text.split_whitespace().collect();
            for w in &words {
                assert!(rule.matches(w), "seed {seed}: '{w}' does not end in 'tion'");
                assert!(
                    w.chars().all(|c| TINY_POOL_KEYS.contains(&c)),
                    "seed {seed}: disallowed char in '{w}'",
                );
            }

            // Repetition is expected here and is the whole point of
            // giving up on rejection; degenerating into one word is not.
            // Both bounds are deliberately loose: they say "the pool is
            // still being drawn from", not "the sampler emits this exact
            // mix". A measured run at this length uses all eight words
            // with a longest back-to-back run of three.
            let distinct: std::collections::HashSet<&&str> = words.iter().collect();
            assert!(
                distinct.len() >= 4,
                "seed {seed}: only {} distinct words out of a pool of eight: {text:?}",
                distinct.len(),
            );
            let run = longest_repeat_run(&words);
            assert!(
                run <= 6,
                "seed {seed}: the same word {run} times in a row: {text:?}",
            );
        }
    }

    #[test]
    fn pattern_focus_fills_a_short_fragment_from_a_tiny_pool() {
        // 20 is the bottom of the same range. Two or three "-tion" words
        // clear it, so the retry bound is never reached: the check is
        // that the short end is not a special case, and in particular
        // that the target is met rather than undershot by the one word
        // that happened to overshoot it.
        let rule = FocusRule::Suffix("tion");
        let filter = make_filter_rule(&TINY_POOL_KEYS, rule);

        for seed in [1u32, 42, 7777] {
            let mut gen = WordGenerator::with_seed(seed);
            let text = gen.generate_fragment(&filter, 20);
            assert!(
                text.len() >= 20,
                "seed {seed}: fragment stopped at {} chars",
                text.len()
            );
            for w in text.split_whitespace() {
                assert!(rule.matches(w), "seed {seed}: '{w}' does not end in 'tion'");
            }
        }
    }

    #[test]
    fn unmatchable_pattern_falls_back_to_an_unfocused_word() {
        // '-ment' needs an 'm', which this alphabet lacks, so no dictionary
        // word can match. The generator must produce ordinary phonetic
        // words rather than a repeated-filler word.
        let keys: Vec<char> = ('a'..='z').filter(|&c| c != 'm').collect();
        let filter = make_filter_rule(&keys, FocusRule::Suffix("ment"));
        let mut gen = WordGenerator::with_seed(2024);

        let words: Vec<String> = (0..10).map(|_| gen.next_word(&filter)).collect();
        for w in &words {
            assert!(w.len() >= MIN_WORD_LEN, "filler-length word '{w}'");
            for c in w.chars() {
                assert!(keys.contains(&c), "disallowed char '{c}' in '{w}'");
            }
            // The degenerate filler is one character repeated; a real
            // generated word is not.
            let first = w.chars().next().unwrap();
            assert!(
                !w.chars().all(|c| c == first),
                "word '{w}' looks like the degenerate filler"
            );
        }
        let distinct: std::collections::HashSet<&String> = words.iter().collect();
        assert!(
            distinct.len() > 1,
            "fallback produced a constant word: {words:?}"
        );
    }

    #[test]
    fn non_alphabetic_key_focus_still_produces_a_clean_fragment() {
        // A `Key` focus outside the alphabet cannot be satisfied by any
        // dictionary word, and treating it as impossible rather than as
        // unfocused used to hand back empty words: the fragment came out
        // with leading and doubled spaces. It must read like ordinary
        // text. The full English alphabet fills the pool with real words;
        // the Greek starters fit one, so the rest is phonetic padding,
        // which must drop the focus too rather than plant a space.
        let english: Vec<char> = ('a'..='z').collect();
        let greek = unlocked(Language::Greek, 6);
        for (lang, keys) in [(Language::English, english), (Language::Greek, greek)] {
            let filter = make_filter_focused(&keys, ' ');
            let mut gen = WordGenerator::with_seed_for(4242, lang);
            let pool = gen.natural_word_pool(&filter);
            assert!(
                pool.iter().all(|w| !w.is_empty() && !w.contains(' ')),
                "{}: {pool:?}",
                lang.code()
            );

            for _ in 0..20 {
                let text = gen.generate_fragment(&filter, 100);
                assert!(!text.starts_with(' '), "leading space in: {text:?}");
                assert!(!text.ends_with(' '), "trailing space in: {text:?}");
                assert!(!text.contains("  "), "doubled space in: {text:?}");
                for word in text.split(' ') {
                    assert!(!word.is_empty(), "empty word in: {text:?}");
                    assert!(
                        word.chars().all(|c| keys.contains(&c)),
                        "disallowed char in '{word}'"
                    );
                }
            }
        }
    }

    #[test]
    fn key_focus_still_uses_the_degenerate_filler() {
        // The existing behaviour for a single key is untouched: 'q' and 'z'
        // make no real or phonetic word, so filler is all that is left.
        let keys = vec!['q', 'z'];
        let filter = make_filter_focused(&keys, 'q');
        let mut gen = WordGenerator::with_seed(123);
        let w = gen.phonetic_next_word(&filter);
        assert_eq!(w, "qqq");
    }

    /// Smoke test specified in the order-4 upgrade plan: generate 10
    /// words with the most common English keys, focused on 'e', and
    /// verify each word contains 'e', uses only allowed characters,
    /// and falls within the 3..=10 character word-length window.
    ///
    /// This drives the phonetic path directly so it remains a pure
    /// regression test for the order-4 model, independent of the
    /// dictionary blend layered on top.
    #[test]
    fn order4_smoke_test_focused_e() {
        let keys = vec!['e', 't', 'a', 'o', 'i', 'n'];
        let filter = make_filter_focused(&keys, 'e');
        let mut gen = WordGenerator::with_seed(0x5eed_b00b);

        let mut words = Vec::with_capacity(10);
        while words.len() < 10 {
            let w = gen.phonetic_next_word(&filter);
            words.push(w);
        }

        for word in &words {
            assert!(
                word.contains('e'),
                "focused key 'e' missing from word '{}'",
                word
            );
            assert!(
                word.len() >= 3 && word.len() <= 10,
                "word '{}' length {} outside 3..=10",
                word,
                word.len()
            );
            for ch in word.chars() {
                assert!(
                    keys.contains(&ch),
                    "word '{}' contains disallowed char '{}'",
                    word,
                    ch
                );
            }
        }
    }

    /// Check each transition from the word boundary through the prefix.
    fn assert_focused_words_read_like_the_model(lang: Language, keys: &[char], focused: char) {
        for seed in [1u32, 42, 7777] {
            let filter = make_filter_focused(keys, focused);
            let mut gen = WordGenerator::with_seed_for(seed, lang);
            let mut checked = false;
            for _ in 0..200 {
                let Some(word) = gen.try_phonetic_word(&filter) else {
                    continue;
                };
                checked = true;
                let mut history = [TransitionTable::SPACE; HISTORY_LEN];
                for c in word.chars().take(MIN_WORD_LEN) {
                    let i = gen
                        .table
                        .char_to_idx(c)
                        .unwrap_or_else(|| panic!("{lang:?}: '{c}' outside the model"));
                    assert_ne!(
                        gen.table.segment(&history)[i],
                        0,
                        "seed {seed}: '{word}' opens with a letter the model cannot read at that position"
                    );
                    history.copy_within(1.., 0);
                    history[HISTORY_LEN - 1] = i;
                }
                assert!(word.contains(focused), "seed {seed}: '{word}'");
            }
            assert!(checked, "{lang:?} seed {seed}: no phonetic words");
        }
    }

    #[test]
    fn focused_words_start_from_letters_the_model_can_read() {
        assert_focused_words_read_like_the_model(
            Language::English,
            Language::English.letters(),
            'e',
        );
        assert_focused_words_read_like_the_model(
            Language::Turkish,
            &unlocked(Language::Turkish, 8),
            'u',
        );
        assert_focused_words_read_like_the_model(
            Language::Greek,
            &unlocked(Language::Greek, 6),
            'ε',
        );
    }

    #[test]
    fn the_prefix_list_holds_the_models_own_word_starts() {
        let gen = WordGenerator::with_seed(7);
        let table = &gen.table;
        let mut prefixes = 0usize;
        for (i, bucket) in gen.prefixes.by_last_char.iter().enumerate() {
            let last = table.idx_to_char(i);
            for prefix in bucket {
                prefixes += 1;
                assert!(
                    !prefix.is_empty() && prefix.chars().count() <= MIN_WORD_LEN,
                    "'{prefix}' outside 1..={MIN_WORD_LEN}"
                );
                assert!(!prefix.contains(' '), "'{prefix}' crosses a word boundary");
                assert_eq!(
                    prefix.chars().last(),
                    Some(last),
                    "'{prefix}' bucketed wrong"
                );
                // Reachable from a word start, letter by letter.
                let mut history = [TransitionTable::SPACE; HISTORY_LEN];
                for c in prefix.chars() {
                    let j = table.char_to_idx(c).expect("model letter");
                    assert_ne!(
                        table.segment(&history)[j],
                        0,
                        "'{prefix}' not model-reachable"
                    );
                    history.copy_within(1.., 0);
                    history[HISTORY_LEN - 1] = j;
                }
                // Filed once per distinct letter, upstream's weighting.
                let distinct: HashSet<char> = prefix.chars().collect();
                let copies = bucket.iter().filter(|other| *other == prefix).count();
                assert_eq!(
                    copies,
                    distinct.len(),
                    "'{prefix}' copies in '{}'-bucket",
                    last
                );
            }
        }
        assert!(
            prefixes > 1000,
            "prefix list suspiciously small: {prefixes}"
        );
    }

    #[test]
    fn pick_prefix_refuses_unfitting_letters_and_falls_back_to_the_key() {
        for (lang, keys, focus, expected) in [
            (Language::English, vec!['q', 'z'], 'q', Some(vec!["q"])),
            (
                Language::Belarusian,
                unlocked(Language::Belarusian, 6),
                'ы',
                None,
            ),
        ] {
            let mut gen = WordGenerator::with_seed_for(1, lang);
            let filter = make_filter_focused(&keys, focus);
            assert_eq!(
                gen.prefixes.candidates(&gen.table, &filter, focus),
                expected,
                "{lang:?}"
            );
            assert_eq!(
                gen.pick_prefix(&filter, focus),
                focus.to_string(),
                "{lang:?}"
            );
        }
    }

    #[test]
    fn turkish_phonetic_words_use_turkish_letters_and_char_lengths() {
        // Starter set plus the next few letters, which already include
        // the dotless 'ı' and 'ü'.
        let keys: Vec<char> = Language::Turkish.unlock_order()[..12].to_vec();
        let filter = LetterFilter::new(&keys, Some(FocusRule::Key('ü')));
        let mut gen = WordGenerator::with_seed_for(42, Language::Turkish);
        gen.set_natural_words(false);
        let text = gen.generate_fragment(&filter, 100);
        assert!(text.chars().count() >= 100, "{text}");
        for word in text.split_whitespace() {
            assert!(
                word.contains('ü'),
                "focus 'ü' missing from '{word}' in {text}"
            );
            let n = word.chars().count();
            assert!((3..=10).contains(&n), "'{word}' has {n} chars");
            for c in word.chars() {
                assert!(keys.contains(&c), "disallowed '{c}' in '{word}'");
            }
        }
    }

    #[test]
    fn word_length_bounds_count_characters_not_bytes() {
        // 'ü' takes two bytes in UTF-8, and a focused word carries it in
        // its first three letters, so a length bound counted in bytes
        // would stop every such word at nine letters. The full alphabet
        // makes long words common enough to reach the bound.
        let keys: Vec<char> = Language::Turkish.letters().to_vec();
        let filter = LetterFilter::new(&keys, Some(FocusRule::Key('ü')));
        let mut gen = WordGenerator::with_seed_for(42, Language::Turkish);
        let lens: Vec<usize> = (0..1000)
            .map(|_| gen.phonetic_next_word(&filter).chars().count())
            .collect();
        assert!(
            lens.iter()
                .all(|n| (MIN_WORD_LEN..=MAX_WORD_LEN).contains(n)),
            "{lens:?}"
        );
        assert_eq!(lens.iter().max(), Some(&MAX_WORD_LEN), "{lens:?}");
    }

    #[test]
    fn turkish_natural_words_are_real_turkish_words() {
        let keys: Vec<char> = Language::Turkish.letters().to_vec();
        let filter = LetterFilter::new(&keys, None);
        let mut gen = WordGenerator::with_seed_for(7, Language::Turkish);
        let text = gen.generate_fragment(&filter, 200);
        let words: std::collections::HashSet<&str> = Language::Turkish.wordlist().lines().collect();
        for word in text.split_whitespace() {
            assert!(
                words.contains(word),
                "'{word}' is not in the Turkish word list"
            );
        }
    }

    /// The first `n` letters of `language`'s unlock order: the alphabet
    /// of a profile with `n` letters unlocked.
    fn unlocked(language: Language, n: usize) -> Vec<char> {
        language.unlock_order()[..n].to_vec()
    }

    #[test]
    fn greek_fresh_profile_lessons_are_not_a_few_words_repeated() {
        // A fresh Greek profile, 'ε' focused. Its six letters spell four
        // real words, but three are two letters long, and lessons made of
        // them alone read "τε εν ντε ει ει εν ντε". keybr.com skips the
        // short words and pads the one left with phonetic words.
        let lang = Language::Greek;
        let keys = unlocked(lang, 6);
        let filter = make_filter_focused(&keys, 'ε');
        let gen = WordGenerator::with_seed_for(1, lang);
        assert_eq!(
            gen.dictionary()
                .find(&filter, POOL_MIN_WORD_LEN, POOL_MAX_WORDS),
            ["ντε"]
        );

        for seed in [1u32, 42, 7777] {
            let mut gen = WordGenerator::with_seed_for(seed, lang);
            let text = gen.generate_fragment(&filter, 100);
            let words: Vec<&str> = text.split_whitespace().collect();
            let distinct: std::collections::HashSet<&&str> = words.iter().collect();
            assert!(distinct.len() > 4, "seed {seed}: {text:?}");
            for w in &words {
                assert!(w.contains('ε'), "seed {seed}: focus missing from '{w}'");
                assert!(
                    w.chars().all(|c| keys.contains(&c)),
                    "seed {seed}: disallowed char in '{w}'"
                );
                assert!(w.chars().count() >= 3, "seed {seed}: short word '{w}'");
            }
        }
    }

    #[test]
    fn turkish_lessons_at_eight_letters_are_not_ulu_repeated() {
        // With 'u' focused at eight letters, "ulu" is the only real word
        // that fits, and every lesson used to be "ulu ulu ulu". The
        // phonetic words padding it are what this checks for, not how
        // varied they are: at these letters the model mostly spells "unu".
        let lang = Language::Turkish;
        let keys = unlocked(lang, 8);
        let filter = make_filter_focused(&keys, 'u');
        let gen = WordGenerator::with_seed_for(1, lang);
        assert_eq!(gen.dictionary().find(&filter, 0, usize::MAX), ["ulu"]);

        for seed in [1u32, 42, 7777] {
            let mut gen = WordGenerator::with_seed_for(seed, lang);
            let text = gen.generate_fragment(&filter, 100);
            let words: Vec<&str> = text.split_whitespace().collect();
            assert!(words.iter().any(|w| *w != "ulu"), "seed {seed}: {text:?}");
            for w in &words {
                assert!(w.contains('u'), "seed {seed}: focus missing from '{w}'");
                assert!(
                    w.chars().all(|c| keys.contains(&c)),
                    "seed {seed}: disallowed char in '{w}'"
                );
            }
        }
    }

    #[test]
    fn a_lesson_draws_every_word_from_one_pool() {
        // keybr.com builds the pool once per lesson and picks from it.
        // Fourteen of the fifteen words here are phonetic, so a pool
        // rebuilt for each word would let in words from outside it. The
        // fragment builds its pool before it draws anything, so the same
        // seed builds the same pool.
        let lang = Language::Turkish;
        let filter = make_filter_focused(&unlocked(lang, 8), 'u');
        for seed in [1u32, 42, 7777] {
            let pool = WordGenerator::with_seed_for(seed, lang).natural_word_pool(&filter);
            assert_eq!(pool.len(), POOL_MIN_WORDS, "seed {seed}: {pool:?}");
            let mut gen = WordGenerator::with_seed_for(seed, lang);
            let text = gen.generate_fragment(&filter, 500);
            for w in text.split_whitespace() {
                assert!(
                    pool.iter().any(|p| p == w),
                    "seed {seed}: '{w}' is not in the lesson's pool {pool:?}"
                );
            }
        }
    }

    #[test]
    fn lessons_pick_uniformly_from_the_pool() {
        // keybr.com's `randomSample`: every word of the pool is equally
        // likely, the least common of the thousand as much as the most
        // common. Each half of the pool should take half the picks; a
        // biased pick would starve the second half.
        let keys = Language::English.letters().to_vec();
        let filter = make_filter(&keys);
        let mut gen = WordGenerator::with_seed(42);
        let pool = gen
            .dictionary()
            .find(&filter, POOL_MIN_WORD_LEN, POOL_MAX_WORDS);
        assert_eq!(pool.len(), POOL_MAX_WORDS);
        let rank: std::collections::HashMap<&str, usize> =
            pool.iter().enumerate().map(|(i, w)| (*w, i)).collect();

        let mut halves = [0usize; 2];
        for _ in 0..40 {
            let text = gen.generate_fragment(&filter, 500);
            for w in text.split_whitespace() {
                halves[rank[w] * 2 / pool.len()] += 1;
            }
        }
        let total = halves[0] + halves[1];
        // Over some three thousand picks, 45 to 55 percent is more than
        // five standard deviations either side of a fair half.
        assert!(
            (45..=55).contains(&(halves[1] * 100 / total)),
            "second half of the pool got {} of {total} picks",
            halves[1]
        );
    }

    #[test]
    fn lessons_skip_two_letter_words() {
        // These nine letters spell eleven two-letter words ("to", "it",
        // "is", "at" and more). The word list keeps them for combination
        // drills, but keybr.com never puts one in a lesson.
        let keys = unlocked(Language::English, 9);
        for focus in [None, Some(FocusRule::Key('s')), Some(FocusRule::Key('t'))] {
            let filter = LetterFilter::new(&keys, focus);
            let mut gen = WordGenerator::with_seed(42);
            let short: Vec<&str> = gen
                .dictionary()
                .find(&filter, 0, usize::MAX)
                .into_iter()
                .filter(|w| w.chars().count() < 3)
                .collect();
            assert!(!short.is_empty(), "{focus:?}: no two-letter word fits");

            let pool = gen.natural_word_pool(&filter);
            assert!(
                pool.iter().all(|w| w.chars().count() >= 3),
                "{focus:?}: short word in the pool {pool:?}"
            );
            for _ in 0..5 {
                let text = gen.generate_fragment(&filter, 200);
                for w in text.split_whitespace() {
                    assert!(w.chars().count() >= 3, "{focus:?}: '{w}' in {text:?}");
                }
            }
        }
    }

    #[test]
    fn fifteen_real_words_need_no_padding() {
        // With fifteen or more real words that fit, keybr.com adds no
        // phonetic words: the pool is the real words alone, and every word
        // of the lesson is real. A fresh English profile ('e' focused) has
        // 22; 'l' focused on the same letters has exactly fifteen, the
        // edge of the rule.
        let keys = unlocked(Language::English, 6);
        let words: std::collections::HashSet<&str> = Language::English.wordlist().lines().collect();
        for (focus, fit) in [('e', 22), ('l', POOL_MIN_WORDS)] {
            let filter = make_filter_focused(&keys, focus);
            let mut gen = WordGenerator::with_seed(42);
            let real = gen
                .dictionary()
                .find(&filter, POOL_MIN_WORD_LEN, POOL_MAX_WORDS);
            assert_eq!(real.len(), fit, "'{focus}': {real:?}");
            assert_eq!(gen.natural_word_pool(&filter), real, "'{focus}'");

            for seed in [1u32, 42, 7777] {
                let mut gen = WordGenerator::with_seed(seed);
                let text = gen.generate_fragment(&filter, 200);
                for w in text.split_whitespace() {
                    assert!(
                        words.contains(w),
                        "'{focus}', seed {seed}: '{w}' is not real"
                    );
                }
            }
        }
    }

    #[test]
    fn lessons_draw_from_the_thousand_most_common_words() {
        // keybr.com's `.slice(0, 1000)`. With every letter unlocked and no
        // focus, the pool is the first thousand words of three letters or
        // more in the word list, which is most common first. Two-letter
        // words are skipped, not counted, so the thousandth is past line
        // 1,000 of the file.
        let keys = Language::English.letters().to_vec();
        let filter = make_filter(&keys);
        let top: Vec<&str> = Language::English
            .wordlist()
            .lines()
            .filter(|w| w.chars().count() >= 3)
            .take(1000)
            .collect();
        let mut gen = WordGenerator::with_seed(42);
        assert_eq!(gen.natural_word_pool(&filter), top);

        let top: std::collections::HashSet<&str> = top.into_iter().collect();
        for _ in 0..10 {
            let text = gen.generate_fragment(&filter, 500);
            for w in text.split_whitespace() {
                assert!(top.contains(w), "'{w}' is not among the 1,000 most common");
            }
        }
    }

    #[test]
    fn padding_never_uses_the_degenerate_filler() {
        // When the phonetic model dead-ends, `phonetic_next_word` falls
        // back to the focus key tripled. keybr.com never shows that, so
        // the padding skips the draw instead. A fresh Ukrainian profile
        // ('и' focused, nine real words) and a fresh Greek one ('ε', one
        // real word) dead-end often enough that filler padding put "иии"
        // in most Ukrainian lessons.
        for (lang, focus) in [(Language::Ukrainian, 'и'), (Language::Greek, 'ε')] {
            let keys = unlocked(lang, 6);
            let filter = make_filter_focused(&keys, focus);
            let filler: String = [focus; 3].iter().collect();
            let mut gen = WordGenerator::with_seed_for(31, lang);
            for _ in 0..100 {
                let pool = gen.natural_word_pool(&filter);
                assert!(
                    pool.iter().all(|w| *w != filler),
                    "{}: filler in the pool {pool:?}",
                    lang.code()
                );
                let text = gen.generate_fragment(&filter, 100);
                assert!(
                    text.split_whitespace().all(|w| w != filler),
                    "{}: filler in {text:?}",
                    lang.code()
                );
            }
        }
    }

    #[test]
    fn capitals_and_punctuation_decorate_every_word() {
        // Both chances at 1.0: every word gets a capital and one mark,
        // placed as keybr.com's `mangledWords` places it. A `-` joins a
        // second word that stays plain. The Russian, Ukrainian and
        // Latvian layouts have no `'`, so those lessons never get one.
        // The drill row draws through `next_word` rather than the pool.
        const ALL: &str = ",.!?;:'\"-";
        const NO_APOSTROPHE: &str = ",.!?;:\"-";
        const TARGET: usize = 2000;
        for (lang, focus, marks) in [
            (Language::English, None, ALL),
            (Language::English, Some(FocusRule::Suffix("tion")), ALL),
            (Language::Turkish, None, ALL),
            (Language::Greek, None, ALL),
            (Language::Russian, None, NO_APOSTROPHE),
            (Language::Ukrainian, None, NO_APOSTROPHE),
            (Language::Latvian, None, NO_APOSTROPHE),
        ] {
            let row = format!("{} {focus:?}", lang.code());
            let mut gen = WordGenerator::with_seed_for(42, lang);
            gen.set_capitals(1.0);
            gen.set_punctuation(1.0);
            let text = gen.generate_fragment(&LetterFilter::new(lang.letters(), focus), TARGET);

            let plain = |w: &str| !w.is_empty() && w.chars().all(|c| lang.is_letter(c));
            let capitalised = |w: &str| {
                let mut chars = w.chars();
                chars.next().is_some_and(|first| {
                    !lang.is_letter(first) && lang.is_letter(lang.lower(first))
                }) && chars.all(|c| lang.is_letter(c))
            };
            let mut found = HashSet::new();
            for token in text.split(' ') {
                let first = token.chars().next().unwrap();
                let last = token.chars().last().unwrap();
                let (word, mark) = if matches!(first, '"' | '\'') {
                    assert_eq!(first, last, "{row}: unclosed quote in {token:?}");
                    (&token[1..token.len() - 1], first)
                } else if ",.!?;:".contains(last) {
                    (&token[..token.len() - 1], last)
                } else {
                    let (word, second) = token
                        .split_once('-')
                        .unwrap_or_else(|| panic!("{row}: no mark in {token:?}"));
                    assert!(plain(second), "{row}: joined word in {token:?}");
                    (word, '-')
                };
                assert!(capitalised(word), "{row}: word in {token:?}");
                found.insert(mark);
            }
            let marks: HashSet<char> = marks.chars().collect();
            assert_eq!(found, marks, "{row}: marks used");

            // The length counts the decorated words: the line stops at the
            // first word that reaches the target.
            let len = text.chars().count();
            let last = text.rsplit(' ').next().unwrap().chars().count();
            assert!(
                len >= TARGET && len - last - 1 < TARGET,
                "{row}: length {len}"
            );
        }
    }

    #[test]
    fn a_pool_nothing_fits_holds_only_the_filler() {
        // No real word fits 'q' and 'z', and the phonetic model cannot
        // finish one either. keybr.com pushes "?" so the lesson has
        // something to type; the filler is ours, and it is all there is.
        let filter = make_filter_focused(&['q', 'z'], 'q');
        let mut gen = WordGenerator::with_seed(123);
        assert_eq!(gen.natural_word_pool(&filter), ["qqq"]);
    }
}
