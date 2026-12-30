//! A chapter's HTML as the reader's blocks, for the sources that have words. The News
//! room's walker keeps bold, italics and links and escapes everything else. Ruby (the
//! small reading over a word) can't be drawn above the line: it's shown after the word, in
//! brackets.

use super::model::Block;
use crate::blocks::{self, Block as NewsBlock};
use dom_query::{Document, Selection};

fn from_news(b: NewsBlock) -> Option<Block> {
    Some(match b {
        NewsBlock::Text { md, plain } | NewsBlock::Quote { md, plain } => Block::P { md, plain },
        NewsBlock::Head { text, .. } => Block::Head { text },
        NewsBlock::Code { text } => Block::P { md: String::new(), plain: text },
        NewsBlock::Picture { url, .. } => Block::Picture { url },
        NewsBlock::Video { .. } => return None,
        NewsBlock::Rule => Block::Rule,
    })
}

pub fn blocks_of(html: &str) -> Vec<Block> {
    let doc = Document::from(html);
    let body = doc.select("body");
    let Some(node) = body.nodes().first() else { return Vec::new() };
    let sel = Selection::from(node.clone());
    for n in sel.select("script, style, iframe, rp").nodes() {
        n.remove_from_parent();
    }
    for rt in sel.select("rt").nodes() {
        let reading = rt.text().trim().to_string();
        if reading.is_empty() {
            rt.remove_from_parent();
        } else {
            rt.set_text(format!("（{reading}）"));
        }
    }
    blocks::from_node(node, "").into_iter().filter_map(from_news).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_go_in_brackets() {
        let b = blocks_of("<p>「<ruby><rb>魔王</rb><rp>（</rp><rt>まおう</rt><rp>）</rp></ruby>を倒した」</p><script>x</script>");
        let [Block::P { plain, .. }] = b.as_slice() else { panic!("{b:?}") };
        assert_eq!(plain, "「魔王（まおう）を倒した」");
    }
}
