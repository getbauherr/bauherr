use bauherr_core::releases::areas::area_of;
use bauherr_core::releases::text::{clean, first_words, sentence, title};

use crate::support::{strings, vectors};

#[test]
fn text_helpers_answer_like_the_typescript() {
    for row in vectors("text") {
        let text = row["text"].as_str().unwrap();
        let said = |key: &str| row[key].as_str().unwrap();
        assert_eq!(clean(text), said("clean"), "clean {text:?}");
        assert_eq!(sentence(text, 3), said("sentence3"), "sentence 3 {text:?}");
        assert_eq!(
            sentence(text, 20),
            said("sentence20"),
            "sentence 20 {text:?}"
        );
        assert_eq!(title(text, 2), said("title2"), "title 2 {text:?}");
        assert_eq!(title(text, 4), said("title4"), "title 4 {text:?}");
        assert_eq!(
            first_words(text, 3),
            said("firstWords3"),
            "first words {text:?}"
        );
    }
}

#[test]
fn area_follows_the_first_area_whose_word_occurs() {
    for row in vectors("areas") {
        let input = strings(&row["input"]);
        let texts: Vec<&str> = input.iter().map(String::as_str).collect();
        assert_eq!(area_of(&texts).name(), row["area"], "{input:?}");
    }
}
