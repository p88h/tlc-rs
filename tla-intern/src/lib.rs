//! A tabela de nomes internados: o equivalente de `util.UniqueString` e `util.InternTable` do TLA+
//! Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja NOTICE.
//!
//! No jar, cada nome ou cadeia ganha um número (`tok`) na ordem da primeira internação, numa
//! tabela global, e o programa compara cadeias, valores de modelo e nomes de campo de registro por
//! esse número (e não pelo texto) e estende o fingerprint de uma cadeia com ele. A sequência de
//! internações é, portanto, comportamento (`obsidian-vault/02-Verification/PARITY-AND-EQUIVALENCE.md`).
//!
//! A tabela é uma só para o processo, como `UniqueString.internTbl` é `static` no jar: duas threads
//! que internam o mesmo texto recebem o mesmo número, e a impressão digital não muda com o número
//! de threads. Os números começam em 1. O `Mutex` fica na tabela inteira; o caminho quente da
//! internação é uma busca em `HashMap`.

mod reader;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

/// Quantas vezes a tabela foi esvaziada. Uma thread que leu os textos da tabela de antes esquece a
/// sua cópia deles (veja `reader`).
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// O número de um nome internado, a partir de 1, na ordem da primeira internação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tok(u32);

impl Tok {
    #[inline]
    pub fn get(self) -> u32 {
        self.0
    }

    #[inline]
    pub fn from_raw(raw: u32) -> Tok {
        Tok(raw)
    }

    #[inline]
    pub fn compare(self, other: Tok) -> i32 {
        self.0 as i32 - other.0 as i32
    }
}

#[derive(Default)]
struct Table {
    by_text: HashMap<Arc<str>, Tok>,
    /// O texto de cada número: `texts[tok - 1]`.
    texts: Vec<Arc<str>>,
}

static TABLE: LazyLock<Mutex<Table>> = LazyLock::new(|| Mutex::new(Table::default()));

thread_local! {
    /// Os grupos de inicialização estática que já rodaram nesta thread (veja `once`). O número de
    /// um nome não depende disto, porque a tabela é uma só: um grupo que interna de novo recebe os
    /// números que ele já tinha. O que o inicializador monta além dos nomes pode ser de uma thread
    /// (o registro de um módulo), então cada thread roda o seu.
    static GROUPS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// A trava da tabela. Um `panic` de outra thread com a trava na mão não corrompe a tabela, então o
/// `unwrap_or_else(PoisonError::into_inner)` devolve a tabela como ela está.
fn table() -> MutexGuard<'static, Table> {
    TABLE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A tabela que ia para outra thread. A tabela é uma só para o processo, então não há nada a
/// transportar: a ajudante que recebe esta marca lê a mesma tabela da thread de origem (decisão
/// D20). O tipo fica para o chamador que quiser dizer no código onde a tabela atravessa a thread.
pub struct Detached(());

/// A marca da tabela para outra thread. Não move nada: a tabela é compartilhada.
pub fn detach() -> Detached {
    Detached(())
}

/// Instala a tabela na thread. Nada a fazer: a tabela é compartilhada.
pub fn attach(_detached: Detached) {}

/// `UniqueString.uniqueStringOf(text)`: o número do nome, criando-o se for a primeira vez.
pub fn intern(text: &str) -> Tok {
    let mut table = table();
    if let Some(&tok) = table.by_text.get(text) {
        return tok;
    }
    let shared: Arc<str> = Arc::from(text);
    let tok = Tok(table.texts.len() as u32 + 1);
    table.texts.push(Arc::clone(&shared));
    table.by_text.insert(shared, tok);
    tok
}

/// Roda `init` na primeira vez que o grupo `group` é pedido: o equivalente de um inicializador
/// estático de classe do Java, que internava os seus nomes na primeira vez que a classe era usada.
/// Uma `reset` esquece os grupos, como uma JVM nova. O `init` roda fora da trava, porque ele
/// interna e a internação pede a mesma trava.
pub fn once(group: &'static str, init: impl FnOnce()) {
    let first = GROUPS.with(|groups| {
        let mut groups = groups.borrow_mut();
        if groups.contains(&group) {
            false
        } else {
            groups.push(group);
            true
        }
    });
    if first {
        init();
    }
}

/// O nome de um número (`UniqueString.uidToUniqueString`), se existir.
pub fn text_of(tok: Tok) -> Option<Arc<str>> {
    table().texts.get(tok.0 as usize - 1).cloned()
}

/// Chama `with` com o texto do número, sem copiar o texto nem o contar de novo: o caminho quente
/// da impressão digital de uma cadeia lê o texto assim, em vez de pedir uma cópia por valor.
#[inline]
pub fn with_text<R>(tok: Tok, with: impl FnOnce(&str) -> R) -> Option<R> {
    reader::with_text(tok, with)
}

/// A tabela inteira, em ordem de número: o que o dump de internação compara com o do jar.
pub fn snapshot() -> Vec<(Tok, Arc<str>)> {
    table()
        .texts
        .iter()
        .enumerate()
        .map(|(index, text)| (Tok(index as u32 + 1), Arc::clone(text)))
        .collect()
}

/// Quantos nomes a tabela tem.
pub fn len() -> usize {
    table().texts.len()
}

/// Esvazia a tabela: o equivalente de começar numa JVM nova. Os grupos de inicialização da thread
/// também são esquecidos, para que os inicializadores rodem de novo.
pub fn reset() {
    {
        let mut table = table();
        *table = Table::default();
        // com a trava na mão, para que uma thread que atualiza a sua cópia veja a tabela nova
        GENERATION.fetch_add(1, Ordering::Release);
    }
    GROUPS.with(|groups| groups.borrow_mut().clear());
}

thread_local! {
    /// Se esta thread já tem a trava de `exclusive`.
    static HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A trava de quem conta com uma tabela vazia: um teste, uma análise, uma verificação. Quem esvazia
/// a tabela e conta os números toma esta trava antes, e assim a numeração de uma execução não
/// depende da ordem em que as outras rodam. A mesma thread pode tomar a trava de novo (uma
/// verificação toma a trava e chama a análise, que a toma outra vez).
pub fn exclusive() -> Exclusive {
    static GATE: Mutex<()> = Mutex::new(());
    if HELD.with(std::cell::Cell::get) {
        return Exclusive {
            guard: None,
            outermost: false,
        };
    }
    HELD.with(|held| held.set(true));
    Exclusive {
        guard: Some(GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())),
        outermost: true,
    }
}

/// A marca de quem tem a trava de `exclusive`. A thread que já a tinha recebe uma marca vazia: a
/// trava volta quando a marca mais externa cai.
pub struct Exclusive {
    guard: Option<MutexGuard<'static, ()>>,
    outermost: bool,
}

impl Exclusive {
    /// Se esta é a marca mais externa, a que tomou a trava. Quem começa uma execução nova esvazia a
    /// tabela quando é o mais externo, e não quando já está dentro de outra execução (o `process`
    /// de uma verificação interna os nomes do `.cfg` antes de chamar a análise).
    pub fn is_outermost(&self) -> bool {
        self.outermost
    }
}

impl Drop for Exclusive {
    fn drop(&mut self) {
        if self.guard.is_some() {
            HELD.with(|held| held.set(false));
        }
    }
}

/// Marca esta thread como dentro de uma execução que já tem a trava de `exclusive`: é o que a
/// thread filha de uma execução chama ao começar. Ela compartilha a tabela e não toma a trava
/// (tomá-la pararia a thread que a lançou e espera por ela); a marca cai quando a thread acaba.
pub fn inherited() -> Inherited {
    let previous = HELD.with(|held| held.replace(true));
    Inherited { previous }
}

/// A marca de `inherited`: devolve a thread ao que ela era.
pub struct Inherited {
    previous: bool,
}

impl Drop for Inherited {
    fn drop(&mut self) {
        HELD.with(|held| held.set(self.previous));
    }
}

#[cfg(test)]
mod read_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// A trava de um teste que conta com a tabela vazia: fica viva até o fim do teste.
    fn alone() -> Exclusive {
        let gate = exclusive();
        reset();
        gate
    }

    #[test]
    fn numbers_follow_the_first_interning_and_start_at_one() {
        let _alone = alone();
        let a = intern("b");
        let b = intern("a");
        assert_eq!((a.get(), b.get()), (1, 2));
        assert_eq!(intern("b"), a, "internar de novo devolve o mesmo número");
        assert_eq!(len(), 2);
    }

    #[test]
    fn comparison_is_by_number_and_not_by_text() {
        let _alone = alone();
        let late_alphabetically = intern("zebra");
        let early_alphabetically = intern("apple");
        assert!(late_alphabetically.compare(early_alphabetically) < 0);
    }

    #[test]
    fn the_snapshot_lists_every_name_in_number_order() {
        let _alone = alone();
        intern("x");
        intern("y");
        let names: Vec<(u32, String)> = snapshot()
            .into_iter()
            .map(|(tok, text)| (tok.get(), text.to_string()))
            .collect();
        assert_eq!(names, vec![(1, "x".to_string()), (2, "y".to_string())]);
        assert_eq!(text_of(Tok(2)).as_deref(), Some("y"));
        assert_eq!(text_of(Tok(9)), None);
    }

    #[test]
    fn with_text_lends_the_text_without_a_copy() {
        let _alone = alone();
        let tok = intern("emprestado");
        assert_eq!(with_text(tok, |text| text.len()), Some(10));
        assert_eq!(with_text(Tok(9), |text| text.len()), None);
    }

    #[test]
    fn a_group_runs_once_per_table_and_reset_forgets_it() {
        let _alone = alone();
        reset();
        let mut runs = 0;
        once("grupo", || runs += 1);
        once("grupo", || runs += 1);
        assert_eq!(runs, 1);
        reset();
        once("grupo", || runs += 1);
        assert_eq!(runs, 2);
    }

    #[test]
    fn a_group_that_interns_runs_outside_the_table_lock() {
        let _alone = alone();
        reset();
        once("grupo-que-interna", || {
            assert_eq!(intern("do-grupo").get(), 1);
        });
        assert_eq!(len(), 1);
    }

    #[test]
    fn the_table_goes_with_the_helper_thread_and_comes_back() {
        let _alone = alone();
        intern("first");
        let detached = detach();
        let back = std::thread::spawn(move || {
            attach(detached);
            assert_eq!(intern("second").get(), 2, "a ajudante continua a sequência");
            detach()
        })
        .join()
        .expect("thread");
        attach(back);
        assert_eq!(intern("third").get(), 3);
        assert_eq!(len(), 3);
    }

    #[test]
    fn two_threads_give_the_same_text_the_same_number() {
        let _alone = alone();
        intern("compartilhado");
        let first =
            std::thread::spawn(|| (intern("compartilhado").get(), intern("so-da-um").get()))
                .join()
                .expect("thread");
        let second =
            std::thread::spawn(|| (intern("compartilhado").get(), intern("so-dois").get()))
                .join()
                .expect("thread");
        assert_eq!(
            first.0, 1,
            "o número de um texto já internado não depende da thread"
        );
        assert_eq!(second.0, 1);
        assert_ne!(
            first.1, second.1,
            "dois textos novos não podem receber o mesmo número"
        );
        assert_eq!(len(), 3);
    }
}
