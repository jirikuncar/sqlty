use proc_macro2::{Literal, TokenStream};
use quote::quote;
use regex_automata::dfa::{dense, StartKind};
use regex_automata::nfa::thompson;
use regex_automata::util::syntax;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Error, Ident, LitStr, Token};

struct Call {
    first: LitStr,
    source: String,
}

impl Parse for Call {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let first: LitStr = input.parse()?;
        let mut source = first.value();
        while input.peek(LitStr) {
            source += &input.parse::<LitStr>()?.value();
        }
        input.parse::<Option<Token![,]>>()?;
        for Part { name, value } in Punctuated::<Part, Token![,]>::parse_terminated(input)? {
            let hole = format!("{{{name}}}");
            if !source.contains(&hole) {
                return Err(Error::new(name.span(), format!("no {hole} in the pattern")));
            }
            source = source.replace(&hole, &value.value());
        }
        Ok(Self { first, source })
    }
}

struct Part {
    name: Ident,
    value: LitStr,
}

impl Parse for Part {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name = input.parse()?;
        input.parse::<Token![=]>()?;
        let value = input.parse()?;
        Ok(Self { name, value })
    }
}

pub(crate) fn expand(call: TokenStream) -> TokenStream {
    pattern(call).unwrap_or_else(|error| error.to_compile_error())
}

fn pattern(call: TokenStream) -> syn::Result<TokenStream> {
    let Call { first, source } = syn::parse2(call)?;
    let automaton = automaton(&source).map_err(|error| Error::new(first.span(), error))?;
    let (length, bytes) = (automaton.len(), Literal::byte_string(&automaton));
    Ok(quote! {{
        const AUTOMATON: &::sqlty_sql::Aligned<#length> = &::sqlty_sql::Aligned(*#bytes);
        ::sqlty_sql::Pattern::built(#source, &AUTOMATON.0)
    }})
}

fn automaton(source: &str) -> Result<Vec<u8>, String> {
    let bytes = syntax::Config::new().unicode(false).utf8(false);
    let config = dense::Config::new()
        .minimize(true)
        .start_kind(StartKind::Unanchored);
    let dfa = dense::Builder::new()
        .configure(config)
        .syntax(bytes)
        .thompson(thompson::Config::new().utf8(false))
        .build(source)
        .map_err(|error| std::error::Error::source(&error).map_or(error.to_string(), causes))?;
    let (bytes, padding) = dfa.to_bytes_little_endian();
    Ok(bytes.into_iter().skip(padding).collect())
}

fn causes(error: &(dyn std::error::Error + 'static)) -> String {
    match error.source() {
        Some(cause) => causes(cause),
        None => error.to_string(),
    }
}
