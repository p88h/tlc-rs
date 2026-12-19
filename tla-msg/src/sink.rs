//! A saída do processo (o que o TLC escreve em `ToolIO.out`) como um buffer por thread, e o histórico de avisos já impressos.
//!
//! Derivado de `tlc2/output/MP.java e util/ToolIO.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use std::cell::RefCell;
use std::collections::HashSet;
use std::io::Write;

use crate::format::{get_message, MessageClass};

/// Para onde uma linha foi escrita: a saída padrão do processo (`ToolIO.out`) ou o erro padrão
/// (`ToolIO.err`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

/// Quem recebe uma cópia de cada linha que o programa escreve, na ordem e sem mudar o que o
/// terminal (ou o buffer) recebe: o histórico de execuções (card 020). A linha só chega aqui se o
/// limite de saída a deixou passar.
pub trait Tee {
    fn line(&mut self, stream: Stream, text: &str);
}

#[derive(Default)]
struct Output {
    /// A cópia ligada nesta thread, se houver.
    tee: Option<Box<dyn Tee>>,
    lines: Vec<(Stream, String)>,
    warnings_printed: HashSet<String>,
    /// Com o eco ligado, cada linha vai ao fluxo de verdade na hora em que é escrita, em vez de
    /// ficar no buffer: o programa de linha de comando mostra a saída à medida que ela sai.
    echo: bool,
    quiet: bool,
    silenced: bool,
    /// `TLCGlobals.warn`: com `-nowarning` os avisos não saem.
    warnings_off: bool,
    /// `tlc2.module.TLC.OUTPUT`: o arquivo do `-userFile`, que recebe `Print`/`PrintT` no lugar da
    /// saída padrão. `None` é o `OUTPUT == null` do jar.
    user_output: Option<std::io::BufWriter<std::fs::File>>,
}

thread_local! {
    static OUTPUT: RefCell<Output> = RefCell::new(Output::default());
}

/// `ToolIO.out.println(text)`.
pub fn println(text: &str) {
    write_line(Stream::Out, text);
}

/// `ToolIO.err.println(text)`.
pub fn eprintln(text: &str) {
    write_line(Stream::Err, text);
}

/// Liga ou desliga o eco desta thread: ligado, a saída vai direto à saída padrão e ao erro padrão
/// do processo. Um fluxo que não aceita a escrita (um pipe fechado) não derruba a verificação, como
/// o `PrintStream` do Java, que engole o erro.
pub fn set_echo(on: bool) {
    OUTPUT.with(|out| out.borrow_mut().echo = on);
}

struct Silence(bool);

impl Drop for Silence {
    fn drop(&mut self) {
        let previous = self.0;
        OUTPUT.with(|out| out.borrow_mut().silenced = previous);
    }
}

pub fn silenced<R>(run: impl FnOnce() -> R) -> R {
    let previous = OUTPUT.with(|out| std::mem::replace(&mut out.borrow_mut().silenced, true));
    let _restore = Silence(previous);
    run()
}

pub fn set_quiet(on: bool) {
    OUTPUT.with(|out| out.borrow_mut().quiet = on);
}

/// Liga (ou, com `None`, desliga) a cópia das linhas escritas por esta thread. Desligada por padrão,
/// e sem custo além de um teste de `Option` por linha.
pub fn set_tee(tee: Option<Box<dyn Tee>>) {
    OUTPUT.with(|out| out.borrow_mut().tee = tee);
}

/// `-nowarning` (`TLCGlobals.warn = false`): desliga os avisos desta thread.
pub fn set_warnings(on: bool) {
    OUTPUT.with(|out| out.borrow_mut().warnings_off = !on);
}

fn write_line(stream: Stream, text: &str) {
    if OUTPUT.with(|out| out.borrow().silenced) {
        return;
    }
    let muted = OUTPUT.with(|out| {
        let o = out.borrow();
        o.echo && o.quiet
    });
    if !muted && !crate::limits::admit_line(text) {
        return;
    }
    write_line_admitted(stream, text);
}

/// A escrita de uma linha que o limite de saída já admitiu. Um worker da busca em paralelo a
/// admitiu na thread dele; a thread principal a repassa por aqui, sem contar duas vezes.
fn write_line_admitted(stream: Stream, text: &str) {
    OUTPUT.with(|out| {
        let mut out = out.borrow_mut();
        if let Some(tee) = out.tee.as_mut() {
            tee.line(stream, text);
        }
        if !out.echo {
            out.lines.push((stream, text.to_string()));
            return;
        }
        if out.quiet {
            return;
        }
        match stream {
            Stream::Out => {
                let mut handle = std::io::stdout().lock();
                let _ = writeln!(handle, "{text}");
                let _ = handle.flush();
            }
            Stream::Err => {
                let mut handle = std::io::stderr().lock();
                let _ = writeln!(handle, "{text}");
                let _ = handle.flush();
            }
        }
    });
}

/// `-userFile <arquivo>`: abre (e trunca) o arquivo que recebe `TLC.Print`/`TLC.PrintT`
/// (`new BufferedWriter(new FileWriter(new File(file)))`, `TLC.java:731`). Um caminho que não abre
/// é a mensagem de uso do jar; quem chama decide o código de saída.
pub fn set_user_output(path: &std::path::Path) -> Result<(), String> {
    let file = std::fs::File::create(path)
        .map_err(|_| "Error: Failed to create user output log file.".to_string())?;
    OUTPUT.with(|out| out.borrow_mut().user_output = Some(std::io::BufWriter::new(file)));
    Ok(())
}

/// `TLC.OUTPUT` está ligado.
pub fn has_user_output() -> bool {
    OUTPUT.with(|out| out.borrow().user_output.is_some())
}

/// `TLC.Print`/`TLC.PrintT` com `-userFile`: a linha vai ao arquivo e não à saída padrão. Sem
/// `-userFile`, é o `ToolIO.out.println(text)` de sempre.
pub fn user_println(text: &str) {
    if OUTPUT.with(|out| out.borrow().silenced) {
        return;
    }
    if has_user_output() {
        OUTPUT.with(|out| {
            if let Some(writer) = out.borrow_mut().user_output.as_mut() {
                let _ = writeln!(writer, "{text}");
            }
        });
    } else {
        println(text);
    }
}

/// O `flush`/`close` do `TLC.OUTPUT` no `finally` de `TLC.process` (`TLC.java:1119-1124`).
pub fn flush_user_output() {
    OUTPUT.with(|out| {
        if let Some(writer) = out.borrow_mut().user_output.as_mut() {
            let _ = writer.flush();
        }
    });
}

/// Tira o que foi escrito na saída padrão até agora, uma linha por item (sem o `\n` final de
/// cada uma); o que foi escrito no erro padrão fica.
pub fn take() -> Vec<String> {
    OUTPUT.with(|out| {
        let mut out = out.borrow_mut();
        let (printed, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut out.lines)
            .into_iter()
            .partition(|(stream, _)| *stream == Stream::Out);
        out.lines = rest;
        printed.into_iter().map(|(_, text)| text).collect()
    })
}

/// Tira tudo o que foi escrito até agora, nas duas saídas, na ordem em que foi escrito.
pub fn take_records() -> Vec<(Stream, String)> {
    OUTPUT.with(|out| std::mem::take(&mut out.borrow_mut().lines))
}

/// Escreve de novo uma linha que outra thread guardou (CD-TLARS-091): a thread da busca em
/// paralelo junta o que escreveu, e a principal a repassa ao seu buffer (ou ao terminal) na ordem
/// do histórico.
pub fn push_record(stream: Stream, text: &str) {
    write_line_admitted(stream, text);
}

/// Esvazia o buffer e o histórico e desliga o eco: o equivalente de uma JVM nova.
pub fn reset() {
    OUTPUT.with(|out| *out.borrow_mut() = Output::default());
}

pub(crate) fn warning_history_is_empty() -> bool {
    OUTPUT.with(|out| out.borrow().warnings_printed.is_empty())
}

/// `TLCGlobals.tool`: o protocolo `@!@!@STARTMSG ... @!@!@` que o Toolbox lê (card CD-TLARS-049).
///
/// Como o `-debug`: global em produção, por thread nos testes, para o `-tool` ligado num teste não
/// vazar para a captura de outro que roda em paralelo (mesma razão do CD-TLARS-053).
#[cfg(not(test))]
static TOOL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static TOOL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `TLCGlobals.tool = true`.
pub fn set_tool(on: bool) {
    #[cfg(not(test))]
    TOOL.store(on, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    TOOL.with(|flag| flag.set(on));
}

/// `TLCGlobals.tool`.
pub fn tool() -> bool {
    #[cfg(not(test))]
    {
        TOOL.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(test)]
    {
        TOOL.with(|flag| flag.get())
    }
}

/// O número da classe em `MP` (`NONE`, `ERROR`, `TLCBUG`, `WARNING`, `STATE`).
fn class_number(class: MessageClass) -> i32 {
    match class {
        MessageClass::None => 0,
        MessageClass::Error => 1,
        MessageClass::TlcBug => 2,
        MessageClass::Warning => 3,
        MessageClass::State => 4,
    }
}

/// `MP.getMessage`/`MP.getMessage0`: no modo `-tool` a mensagem vai sem o prefixo da classe e
/// embrulhada entre as duas linhas do protocolo, como o `MP.getMessage` do jar.
fn emit(class: MessageClass, code: i32, parameters: &[String]) {
    debug_enter(class, code);
    debug_get_message(code, parameters);
    if tool() {
        let text = crate::format::get_message_bare(class, code, parameters);
        println(&format!(
            "@!@!@STARTMSG {code}:{} @!@!@\n{text}\n@!@!@ENDMSG {code} @!@!@",
            class_number(class)
        ));
    } else {
        println(&get_message(class, code, parameters));
    }
    debug_leave(class);
}

/// `MP.printMessage` de um texto que o chamador montou (o jar também o embrulha no modo `-tool`).
/// `parameters` são os do `MP.printMessage` do original, que o rastro do `-debug` ecoa.
pub fn print_message_text_with(code: i32, text: &str, parameters: &[String]) {
    debug_enter(MessageClass::None, code);
    debug_get_message(code, parameters);
    if tool() {
        println(&format!(
            "@!@!@STARTMSG {code}:0 @!@!@\n{text}\n@!@!@ENDMSG {code} @!@!@"
        ));
    } else {
        println(text);
    }
    debug_leave(MessageClass::None);
}

/// `TLCGlobals.debug`: com `-debug`, cada chamada de `MP` e do model checker deixa o rastro que o
/// `DebugPrinter` do jar imprime.
///
/// Em producao e uma flag global, como no jar. Nos testes e por thread: os testes rodam em
/// paralelo e um `set_debug(true)` vazaria para a captura de outro teste (CD-TLARS-053).
#[cfg(not(test))]
static DEBUG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static DEBUG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// O id da thread no prefixo do rastro: o da thread principal do TLC nesta JVM (o jar imprime o id
/// do worker nos erros, que a busca sequencial do port nao tem).
const DEBUG_THREAD: &str = "3";

/// `TLCGlobals.debug = true`.
pub fn set_debug(on: bool) {
    #[cfg(not(test))]
    DEBUG.store(on, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    DEBUG.with(|flag| flag.set(on));
}

/// `TLCGlobals.debug`.
pub fn debug() -> bool {
    #[cfg(not(test))]
    {
        DEBUG.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(test)]
    {
        DEBUG.with(|flag| flag.get())
    }
}

/// `DebugPrinter.print(message)`: `<thread>\t<message>` na saída padrão, só com `-debug`.
pub fn debug_line(message: &str) {
    if debug() {
        write_line(Stream::Out, &format!("{DEBUG_THREAD}\t{message}"));
    }
}

/// O rastro do `MP.getMessage`, na ordem do jar.
fn debug_get_message(code: i32, parameters: &[String]) {
    debug_line(&format!(
        "entering MP.getMessage() with error code {code} and {} parameters",
        parameters.len()
    ));
    for (index, parameter) in parameters.iter().enumerate() {
        debug_line(&format!("param {index}: '{parameter}'"));
    }
    debug_line("Leaving getMessage()");
}

/// O rastro de entrada de quem chama o `getMessage`, com o nome que o jar usa em cada método.
fn debug_enter(class: MessageClass, code: i32) {
    let text = match class {
        MessageClass::None => format!("entering printMessage(int, String[]) with errorCode {code}"),
        MessageClass::Error => format!("entering printError(int, String[]) with errorCode {code}"),
        MessageClass::Warning => {
            format!("entering printWarning(int, String[]) with errorCode {code}")
        }
        MessageClass::TlcBug => {
            format!("entering printTLCBug(int, String[]) with errorCode {code}")
        }
        MessageClass::State => "entering printState(String[])".to_string(),
    };
    debug_line(&text);
}

/// O rastro de saída. O `printMessage` do jar escreve `printError` e um espaço a mais; é o texto
/// do próprio original e fica igual.
fn debug_leave(class: MessageClass) {
    let text = match class {
        MessageClass::None => "leaving printError(int, String[]) with errorCode ",
        MessageClass::Error => "leaving printError(int, String[])",
        MessageClass::Warning => "leaving printWarning(int, String[])",
        MessageClass::TlcBug => "leaving printTLCBug(int, String[])",
        MessageClass::State => "leaving printState(String[])",
    };
    debug_line(text);
}

/// `MP.printError(errorCode, parameters)`: imprime o erro e devolve o código.
pub fn print_error(code: i32, parameters: &[String]) -> i32 {
    emit(MessageClass::Error, code, parameters);
    code
}

/// `MP.printMessage(errorCode, parameters)`: uma mensagem sem classe.
pub fn print_message(code: i32, parameters: &[String]) {
    emit(MessageClass::None, code, parameters);
}

/// `MP.printState(code, parameters, state, num)`: o estado de um traço. No modo `-tool` a mensagem
/// leva a classe `STATE` (o `4` do protocolo) e o mesmo embrulho das outras.
pub fn print_state(code: i32, parameters: &[String]) {
    emit(MessageClass::State, code, parameters);
}

/// `MP.printWarning(errorCode, parameters)`: imprime o aviso, se ainda não foi impresso.
pub fn print_warning(code: i32, parameters: &[String]) {
    debug_enter(MessageClass::Warning, code);
    if OUTPUT.with(|out| {
        let state = out.borrow();
        state.warnings_off || state.silenced
    }) {
        debug_leave(MessageClass::Warning);
        return;
    }
    debug_get_message(code, parameters);
    // Como no `MP.printWarning`: a mensagem (com o lembrete, no primeiro aviso) é montada antes de
    // registrar a chave; a repetição tem outra chave (sem o lembrete) e ainda sai uma vez.
    let bare = crate::format::get_message_bare(MessageClass::Warning, code, parameters);
    let full = get_message(MessageClass::Warning, code, parameters);
    let first_time = OUTPUT.with(|out| out.borrow_mut().warnings_printed.insert(bare.clone()));
    if first_time {
        if tool() {
            println(&format!(
                "@!@!@STARTMSG {code}:3 @!@!@\n{bare}\n@!@!@ENDMSG {code} @!@!@"
            ));
        } else {
            println(&full);
        }
    }
    debug_leave(MessageClass::Warning);
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;
