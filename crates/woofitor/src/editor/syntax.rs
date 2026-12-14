use gpui::{Context, SharedString};
use std::sync::Arc;

use woofitor_core::Syntax;

use super::EditorView;
use crate::languages::{GlobalLanguages, Grammar};

impl EditorView {
    pub fn detect_language(&mut self, cx: &mut Context<Self>) {
        let languages = cx.global::<GlobalLanguages>().0.clone();
        let name = self.language_for_path(cx);
        if name == self.grammar.as_ref().map(|g| g.name.clone()) {
            return;
        }
        let Some(name) = name else {
            self.set_grammar(None, cx);
            return;
        };
        let Some(loading) = languages.update(cx, |languages, cx| languages.grammar(&name, cx))
        else {
            return;
        };

        cx.spawn(async move |this, cx| {
            let Ok(grammar) = loading.await else {
                return;
            };
            this.update(cx, |this, cx| this.set_grammar(Some(grammar), cx))
                .ok();
        })
        .detach();
    }

    fn language_for_path(&self, cx: &Context<Self>) -> Option<SharedString> {
        let path = self.document.path()?;
        cx.global::<GlobalLanguages>().0.read(cx).for_path(path)
    }

    fn set_grammar(&mut self, grammar: Option<Arc<Grammar>>, cx: &mut Context<Self>) {
        let syntax = match &grammar {
            Some(grammar) => {
                if self.language_for_path(cx).as_ref() != Some(&grammar.name) {
                    return;
                }
                let parser = cx
                    .global::<GlobalLanguages>()
                    .0
                    .read(cx)
                    .parser(grammar);
                match parser {
                    Ok(parser) => Some(Syntax::new(parser)),
                    Err(err) => {
                        eprintln!("woofitor: can't create {} parser: {err}", grammar.name);
                        return;
                    }
                }
            }
            None => None,
        };

        self.grammar = grammar;
        self.document.set_syntax(syntax);
        self.reparse(cx);
        cx.notify();
    }

    pub(super) fn reparse(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.document.start_parse() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let parsed = cx
                .background_executor()
                .spawn(async move { job.run() })
                .await;
            this.update(cx, |this, cx| {
                if this.document.finish_parse(parsed) {
                    this.reparse(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
