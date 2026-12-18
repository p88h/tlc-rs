//! O leitor de `.cfg`: um laço escrito à mão sobre o léxico de TLA+ no estado `Spec`, que o TLC
//! usa no lugar de uma gramática. O que o léxico recusa vira, para o leitor, o fim do arquivo;
//! e o texto nulo desse token falso faz o Java lançar `NullPointerException` onde ele o compara.
//!
//! Derivado de `ModelConfig.parse`, `parseValue` e `getNextToken`, em
//! `tlc2/tool/impl/ModelConfig.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b), linhas 140-517.
//! Licença MIT do original: veja NOTICE.

use super::error::{ConfigError, ConfigFailure};
use super::model::{ConfigValue, ConstantLine, ModelConfig};
use crate::lexer::{LexState, Lexer};
use crate::token::TokenKind;

/// As palavras-chave do `.cfg`: qualquer uma delas encerra a seção em andamento.
const KEYWORDS: [&str; 20] = [
    "CONSTANT",
    "CONSTANTS",
    "CONSTRAINT",
    "CONSTRAINTS",
    "ACTION_CONSTRAINT",
    "ACTION_CONSTRAINTS",
    "INVARIANT",
    "INVARIANTS",
    "INIT",
    "NEXT",
    "VIEW",
    "SYMMETRY",
    "SPECIFICATION",
    "PROPERTY",
    "PROPERTIES",
    "TYPE",
    "TYPE_CONSTRAINT",
    "CHECK_DEADLOCK",
    "POSTCONDITION",
    "POSTCONDITIONS",
];

type Outcome<T> = Result<T, ConfigFailure>;

/// Um token como o `ModelConfig` o vê. `image` é `None` no token `EOF` que `getNextToken`
/// fabrica quando o léxico recusa um trecho.
struct Tok {
    kind: TokenKind,
    image: Option<String>,
}

impl Tok {
    fn is_eof(&self) -> bool {
        self.kind == TokenKind::Eof
    }

    /// `tt.image.equals(text)`: com texto nulo, `NullPointerException`.
    fn is(&self, text: &str) -> Outcome<bool> {
        match &self.image {
            Some(image) => Ok(image == text),
            None => Err(ConfigFailure::null_pointer()),
        }
    }

    /// O texto como o Java o concatena: o nulo vira `"null"`.
    fn text(&self) -> String {
        self.image.clone().unwrap_or_else(|| "null".to_string())
    }

    /// `this.configTbl.get(tt.image) != null`: o texto é uma palavra-chave? O único token sem
    /// texto é o `EOF` que `getNextToken` fabrica, e os chamadores conferem `is_eof()` antes; o
    /// erro fica como o caminho equivalente à `Hashtable` recusando a chave nula.
    fn is_keyword(&self) -> Outcome<bool> {
        match &self.image {
            Some(image) => Ok(KEYWORDS.contains(&image.as_str())),
            None => Err(ConfigFailure::null_pointer()),
        }
    }
}

pub(super) struct Reader {
    lexer: Lexer,
    config: ModelConfig,
    /// `None` enquanto `CHECK_DEADLOCK` não foi dito; o Java guarda `"undef"`.
    check_deadlock: Option<bool>,
    /// As cadeias e os valores de modelo na ordem em que o leitor os criou: criá-los interna o
    /// nome, e o arquivo pode ser recusado depois de alguns já terem sido criados.
    created: Vec<ConfigValue>,
}

impl Reader {
    pub(super) fn parse(text: &str) -> Outcome<ModelConfig> {
        let mut reader = Reader {
            lexer: Lexer::with_state(text, LexState::Spec),
            config: ModelConfig::default(),
            check_deadlock: None,
            created: Vec::new(),
        };
        if let Err(mut failure) = reader.run() {
            failure.created = std::mem::take(&mut reader.created);
            return Err(failure);
        }
        reader.config.check_deadlock = reader.check_deadlock.unwrap_or(true);
        reader.config.created = std::mem::take(&mut reader.created);
        Ok(reader.config)
    }

    /// `getNextToken`: um erro léxico vira um `EOF` sem texto, e o leitor segue como se o arquivo
    /// tivesse acabado ali.
    fn next_token(&mut self) -> Tok {
        match self.lexer.next_token() {
            Ok(token) => Tok {
                kind: token.kind,
                image: Some(token.image),
            },
            Err(_) => Tok {
                kind: TokenKind::Eof,
                image: None,
            },
        }
    }

    fn line(&self) -> u32 {
        self.lexer.begin_line()
    }

    fn run(&mut self) -> Outcome<()> {
        let mut tt = self.next_token();
        while !tt.is_eof() {
            let keyword = tt.text();
            let loc = self.line();
            tt = match keyword.as_str() {
                "INIT" => self.single("INIT", loc, |c| &mut c.init)?,
                "NEXT" => self.single("NEXT", loc, |c| &mut c.next)?,
                "SPECIFICATION" => self.single("SPECIFICATION", loc, |c| &mut c.spec)?,
                "VIEW" => self.single("VIEW", loc, |c| &mut c.view)?,
                "SYMMETRY" => self.single("SYMMETRY", loc, |c| &mut c.symmetry)?,
                "TYPE" => self.single("TYPE", loc, |c| &mut c.type_name)?,
                "TYPE_CONSTRAINT" => {
                    self.single("TYPE_CONSTRAINT", loc, |c| &mut c.type_constraint)?
                }
                "CONSTANT" | "CONSTANTS" => self.constants(loc)?,
                "INVARIANT" | "INVARIANTS" => self.names(|c| &mut c.invariants)?,
                "PROPERTY" | "PROPERTIES" => self.names(|c| &mut c.properties)?,
                "POSTCONDITION" | "POSTCONDITIONS" => self.names(|c| &mut c.postconditions)?,
                "CONSTRAINT" | "CONSTRAINTS" => self.names(|c| &mut c.constraints)?,
                "ACTION_CONSTRAINT" | "ACTION_CONSTRAINTS" => {
                    self.names(|c| &mut c.action_constraints)?
                }
                "CHECK_DEADLOCK" => self.check_deadlock(loc)?,
                _ => {
                    return Err(fail(ConfigError::ExpectedSymbol {
                        line: self.line(),
                        symbol: "a keyword",
                    }))
                }
            };
        }
        Ok(())
    }

    /// Uma palavra-chave que leva um único identificador (`INIT Init`). Devolve o token seguinte.
    fn single(
        &mut self,
        keyword: &'static str,
        loc: u32,
        slot: fn(&mut ModelConfig) -> &mut String,
    ) -> Outcome<Tok> {
        let tt = self.next_token();
        if tt.is_eof() {
            return Err(fail(ConfigError::MissingId { line: loc, keyword }));
        }
        let old = std::mem::replace(slot(&mut self.config), tt.text());
        if !old.is_empty() {
            return Err(fail(ConfigError::TwiceKeyword { line: loc, keyword }));
        }
        Ok(self.next_token())
    }

    /// Uma palavra-chave que leva uma lista de nomes até a próxima palavra-chave. Devolve o token
    /// que a encerrou (a próxima palavra-chave ou o fim).
    fn names(&mut self, slot: fn(&mut ModelConfig) -> &mut Vec<String>) -> Outcome<Tok> {
        loop {
            let tt = self.next_token();
            if tt.is_eof() || tt.is_keyword()? {
                return Ok(tt);
            }
            slot(&mut self.config).push(tt.text());
        }
    }

    fn check_deadlock(&mut self, loc: u32) -> Outcome<Tok> {
        let tt = self.next_token();
        if tt.is_eof() {
            return Err(fail(ConfigError::MissingId {
                line: loc,
                keyword: "CHECK_DEADLOCK",
            }));
        }
        let value = if tt.is("TRUE")? {
            true
        } else if tt.is("FALSE")? {
            false
        } else {
            return Err(fail(ConfigError::ExpectedSymbol {
                line: self.line(),
                symbol: "TRUE or FALSE",
            }));
        };
        if self.check_deadlock.replace(value).is_some() {
            return Err(fail(ConfigError::TwiceKeyword {
                line: loc,
                keyword: "CHECK_DEADLOCK",
            }));
        }
        Ok(self.next_token())
    }

    /// A seção `CONSTANT`: linhas `nome = valor`, `nome(a, b) = valor`, `nome <- outro` e as
    /// formas com módulo (`= [Mod] valor`, `<-[Mod] outro`).
    fn constants(&mut self, loc: u32) -> Outcome<Tok> {
        loop {
            let mut tt = self.next_token();
            if tt.is_eof() || tt.is_keyword()? {
                return Ok(tt);
            }
            // O nome pode ser qualificado, como `frob!bar!glitch` (Bug44).
            let mut name = tt.text();
            tt = self.next_token();
            while tt.is("!")? {
                tt = self.next_token();
                name = format!("{name}!{}", tt.text());
                tt = self.next_token();
            }
            if tt.is("<-")? {
                self.replacement(name)?;
            } else {
                self.assignment(name, tt, loc)?;
            }
        }
    }

    /// `nome <- outro` ou `nome <-[Mod] outro`.
    fn replacement(&mut self, name: String) -> Outcome<()> {
        let mut tt = self.next_token();
        if tt.is("[")? {
            tt = self.next_token();
            if tt.is_eof() {
                return Err(self.expect_id("<-["));
            }
            let module = tt.text();
            tt = self.next_token();
            if !tt.is("]")? {
                return Err(self.expected("]"));
            }
            tt = self.next_token();
            if tt.is_eof() {
                return Err(self.expect_id("<-[mod]"));
            }
            self.config
                .mod_overrides
                .entry(module)
                .or_default()
                .insert(name, tt.text());
        } else {
            if tt.is_eof() {
                return Err(self.expect_id("<-"));
            }
            self.config.overrides.insert(name, tt.text());
        }
        Ok(())
    }

    /// `nome = valor`, `nome(a, b) = valor` ou `nome = [Mod] valor`. `tt` é o token depois do
    /// nome.
    fn assignment(&mut self, name: String, mut tt: Tok, loc: u32) -> Outcome<()> {
        let mut values = Vec::new();
        if tt.is("(")? {
            loop {
                tt = self.next_token();
                values.push(self.value(tt)?);
                tt = self.next_token();
                if !tt.is(",")? {
                    break;
                }
            }
            if !tt.is(")")? {
                return Err(fail(ConfigError::General { line: loc }));
            }
            tt = self.next_token();
        }
        if !tt.is("=")? {
            return Err(self.expected("= or <-"));
        }
        tt = self.next_token();
        if tt.is("[")? {
            tt = self.next_token();
            if tt.is_eof() {
                return Err(self.expect_id("=["));
            }
            let module = tt.text();
            tt = self.next_token();
            if !tt.is("]")? {
                return Err(self.expected("]"));
            }
            tt = self.next_token();
            values.push(self.value(tt)?);
            let line = ConstantLine { name, values };
            let table = self.config.mod_constants.entry(module.clone()).or_default();
            self.config.constant_order.push((Some(module), table.len()));
            table.push(line);
        } else {
            values.push(self.value(tt)?);
            self.config
                .constant_order
                .push((None, self.config.constants.len()));
            self.config.constants.push(ConstantLine { name, values });
        }
        Ok(())
    }

    /// `parseValue`: número, texto, `TRUE`, `FALSE`, conjunto ou, para qualquer outro símbolo, um
    /// valor de modelo.
    fn value(&mut self, tt: Tok) -> Outcome<ConfigValue> {
        if tt.kind == TokenKind::NumberLiteral {
            return java_parse_int(&tt.text()).map(ConfigValue::Int);
        }
        if tt.kind == TokenKind::StringLiteral {
            let text = tt.text();
            let inner: String = text
                .chars()
                .skip(1)
                .take(text.chars().count().saturating_sub(2))
                .collect();
            self.created.push(ConfigValue::Str(inner.clone()));
            return Ok(ConfigValue::Str(inner));
        }
        if tt.is("TRUE")? {
            return Ok(ConfigValue::Bool(true));
        }
        if tt.is("FALSE")? {
            return Ok(ConfigValue::Bool(false));
        }
        if tt.is("{")? {
            return self.set();
        }
        if !tt.is_eof() {
            self.created.push(ConfigValue::Model(tt.text()));
            return Ok(ConfigValue::Model(tt.text()));
        }
        Err(self.expected("a value"))
    }

    /// O conjunto depois de `{`: valores separados por vírgulas, até `}`.
    fn set(&mut self) -> Outcome<ConfigValue> {
        let mut elements = Vec::new();
        let mut tt = self.next_token();
        if !tt.is("}")? {
            loop {
                elements.push(self.value(tt)?);
                tt = self.next_token();
                if !tt.is(",")? {
                    break;
                }
                tt = self.next_token();
            }
        }
        if !tt.is("}")? {
            return Err(self.expected("}"));
        }
        Ok(ConfigValue::Set(elements))
    }

    fn expected(&self, symbol: &'static str) -> ConfigFailure {
        fail(ConfigError::ExpectedSymbol {
            line: self.line(),
            symbol,
        })
    }

    fn expect_id(&self, after: &'static str) -> ConfigFailure {
        fail(ConfigError::ExpectId {
            line: self.line(),
            after,
        })
    }
}

fn fail(error: ConfigError) -> ConfigFailure {
    ConfigFailure::config_file(error)
}

/// `Integer.parseInt`: só dígitos decimais, dentro do intervalo de um `int`. Os literais
/// `\\o17`, `\\b101` e `\\hFF` do léxico não são aceitos.
fn java_parse_int(text: &str) -> Outcome<i32> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ConfigFailure::number_format(text));
    }
    text.parse::<i32>()
        .map_err(|_| ConfigFailure::number_format(text))
}
