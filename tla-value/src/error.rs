//! O erro de uma operação sobre valores: o que `Assert.fail`, `EvalException` e `WrongInvocationException` lançam.
//!
//! Derivado de `util/Assert.java, tlc2/tool/EvalException.java e util/WrongInvocationException.java` do TLA+ Tools, tag v1.7.4 (commit 5a47802b). Licença MIT do original: veja
//! NOTICE.

use tla_msg::ec;

/// A classe da exceção de Java.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    /// `util.Assert$TLCRuntimeException`, o que `Assert.fail` lança.
    TlcRuntime,
    /// `tlc2.tool.EvalException`.
    Eval,
    /// `util.WrongInvocationException`.
    WrongInvocation,
    /// A exceção com que quem recebe os estados interrompe a exploração (como `Stop` no
    /// verificador): atravessa o avaliador sem ser capturada.
    Stop,
    /// Um limite de execução do tlc-rs (card 019) levantou a bandeira de parada: o avaliador a
    /// devolve para cima sem que ninguém a trate como erro da especificação. Não existe no jar.
    LimitReached,
    /// `tlc2.tool.FingerprintException`: a exceção que uma operação sobre um valor marcado com a
    /// expressão de origem (`setSource`) embrulha durante a reexecução do estado que falhou. Não é
    /// `EvalException` nem `TLCRuntimeException`: os `catch` dessas duas classes não a pegam.
    Fingerprint,
    JavaPanic,
}

impl ErrorClass {
    /// O nome da classe como o oráculo o escreve.
    pub fn java_name(self) -> &'static str {
        match self {
            ErrorClass::TlcRuntime => "util.Assert$TLCRuntimeException",
            ErrorClass::Eval => "tlc2.tool.EvalException",
            ErrorClass::WrongInvocation => "util.WrongInvocationException",
            ErrorClass::Stop => "tlc2.tool.StopExploration",
            ErrorClass::LimitReached => "tlc-rs.LimitReached",
            ErrorClass::Fingerprint => "tlc2.tool.FingerprintException",
            ErrorClass::JavaPanic => "java.lang.Throwable",
        }
    }
}

/// Uma exceção de Java: a classe, o código de erro (`EC`, ou -1 quando a classe não tem) e a
/// mensagem. Na `FingerprintException` a mensagem e o código são os da causa (o que
/// `getRootCause().getMessage()` devolve) e `origins` guarda a cadeia de valores marcados por onde
/// a exceção passou, a mais interna primeiro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorData {
    pub class: ErrorClass,
    pub code: i32,
    pub message: String,
    pub origins: Vec<u32>,
}

/// O erro de uma operação sobre valores. Os dados ficam numa caixa para que o `Err` caiba num
/// ponteiro: assim `VResult<Value>` e os resultados do avaliador viajam em poucos registradores,
/// e não por um bloco de memória de 56 bytes a cada nó avaliado. Os campos se leem e se mudam como
/// se fossem do próprio erro (`error.class`, `error.message`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueError(Box<ErrorData>);

impl std::ops::Deref for ValueError {
    type Target = ErrorData;

    #[inline]
    fn deref(&self) -> &ErrorData {
        &self.0
    }
}

impl std::ops::DerefMut for ValueError {
    #[inline]
    fn deref_mut(&mut self) -> &mut ErrorData {
        &mut self.0
    }
}

pub type VResult<T> = Result<T, ValueError>;

impl ValueError {
    /// Um erro sem cadeia de origens.
    #[cold]
    fn build(class: ErrorClass, code: i32, message: String) -> ValueError {
        ValueError(Box::new(ErrorData {
            class,
            code,
            message,
            origins: Vec::new(),
        }))
    }

    /// `Assert.fail(reason)`: `TLCRuntimeException` com o código geral.
    pub fn fail(reason: impl Into<String>) -> ValueError {
        ValueError::build(ErrorClass::TlcRuntime, ec::GENERAL, reason.into())
    }

    /// `Assert.fail(errorCode, parameter)`: `TLCRuntimeException` com o código e o texto do
    /// catálogo de mensagens para esse código.
    pub fn fail_code(code: i32, parameter: impl Into<String>) -> ValueError {
        ValueError::build(
            ErrorClass::TlcRuntime,
            code,
            tla_msg::get_message(tla_msg::MessageClass::None, code, &[parameter.into()]),
        )
    }

    /// `Assert.fail(errorCode, parameters)`: como `fail_code` com vários parâmetros.
    pub fn fail_params(code: i32, parameters: &[String]) -> ValueError {
        ValueError::build(
            ErrorClass::TlcRuntime,
            code,
            tla_msg::get_message(tla_msg::MessageClass::None, code, parameters),
        )
    }

    /// A interrupção da exploração pedida por quem recebe os estados.
    pub fn stop() -> ValueError {
        ValueError::build(ErrorClass::Stop, -1, String::new())
    }

    /// A parada por um limite de execução (card 019).
    pub fn limit() -> ValueError {
        ValueError::build(ErrorClass::LimitReached, -1, String::new())
    }

    /// `new WrongInvocationException(message)`.
    pub fn wrong_invocation(message: impl Into<String>) -> ValueError {
        ValueError::build(ErrorClass::WrongInvocation, -1, message.into())
    }

    /// `FingerprintException.getNewHead(value, e)`: a exceção `self`, embrulhada pela operação de um
    /// valor marcado com a expressão `origin`. Uma `FingerprintException` ganha uma cabeça nova; as
    /// outras viram a causa de uma nova; a parada pedida por quem recebe os estados e o limite de
    /// execução passam sem embrulho (não são exceções da especificação).
    pub fn wrapped_by(mut self, origin: u32) -> ValueError {
        match self.class {
            ErrorClass::Stop | ErrorClass::LimitReached => self,
            ErrorClass::Fingerprint => {
                self.origins.push(origin);
                self
            }
            _ => {
                let data = *self.0;
                ValueError(Box::new(ErrorData {
                    class: ErrorClass::Fingerprint,
                    code: data.code,
                    message: data.message,
                    origins: vec![origin],
                }))
            }
        }
    }

    /// `FingerprintException.getNewHead(value, e)` para uma exceção de Java que o código de valores
    /// representa como pânico: a causa é a exceção, e `getMessage()` dela é o texto depois do nome da
    /// classe (vazio se não tem).
    pub fn wrapping_panic(payload: &(dyn std::any::Any + Send), origin: u32) -> ValueError {
        ValueError(Box::new(ErrorData {
            class: ErrorClass::Fingerprint,
            code: -1,
            message: java_message(payload),
            origins: vec![origin],
        }))
    }

    pub fn from_java_panic(payload: &(dyn std::any::Any + Send)) -> ValueError {
        let class = java_class_of_panic(payload);
        let message = java_message(payload);
        ValueError::build(ErrorClass::JavaPanic, -1, format!("{class}: {message}"))
    }

    /// `new EvalException(code, parameters)`: o texto vem do catálogo de mensagens.
    pub fn eval(code: i32, parameters: &[String]) -> ValueError {
        ValueError::build(
            ErrorClass::Eval,
            code,
            tla_msg::get_message(tla_msg::MessageClass::None, code, parameters),
        )
    }
}

/// `Assert.fail(reason)` como retorno: `Err(...)` de qualquer tipo.
pub fn fail<T>(reason: impl Into<String>) -> VResult<T> {
    Err(ValueError::fail(reason))
}

/// `Assert.fail(errorCode, parameter)` como retorno.
pub fn fail_code<T>(code: i32, parameter: impl Into<String>) -> VResult<T> {
    Err(ValueError::fail_code(code, parameter))
}

/// `Assert.fail(errorCode, parameters)` como retorno.
pub fn fail_params<T>(code: i32, parameters: &[String]) -> VResult<T> {
    Err(ValueError::fail_params(code, parameters))
}

/// Uma exceção de Java capturada por um `catch (Throwable e)`: o erro de valor ou o pânico que
/// representa uma exceção que o jar lança sem classe própria (`NullPointerException`, etc.).
pub enum Thrown {
    Error(ValueError),
    Panic(Box<dyn std::any::Any + Send>),
}

/// As classes de exceção de Java que o código de valores representa como pânico, pelo começo da
/// mensagem. Qualquer outro pânico é defeito deste código e não é capturado.
const JAVA_PANICS: &[&str] = &[
    "NullPointerException",
    "ArrayIndexOutOfBoundsException",
    "ClassCastException",
    "IllegalArgumentException",
];

/// `try { ... } catch (Throwable e)`: executa `body` e devolve o que ele lançou, seja um erro de
/// valor ou uma exceção de Java representada como pânico. Quem captura decide se engole ou
/// relança (`rethrow`).
pub fn catch_throwable<T>(body: impl FnOnce() -> VResult<T>) -> Result<T, Thrown> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(Thrown::Error(error)),
        Err(payload) => {
            let text = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied());
            if text.is_some_and(|text| JAVA_PANICS.iter().any(|class| text.starts_with(class))) {
                Err(Thrown::Panic(payload))
            } else {
                std::panic::resume_unwind(payload)
            }
        }
    }
}

/// `e.getMessage()` de uma exceção de Java representada como pânico: o texto depois do nome da
/// classe (`Classe: mensagem`), ou nada se a exceção não tem mensagem.
pub fn java_message(payload: &(dyn std::any::Any + Send)) -> String {
    let text = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    match text.split_once(": ") {
        Some((_, message)) => message.to_string(),
        None => String::new(),
    }
}

/// O nome da classe (sem pacote) da exceção de Java representada como pânico.
pub fn java_class_of_panic(payload: &(dyn std::any::Any + Send)) -> String {
    let text = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    text.split(':').next().unwrap_or_default().to_string()
}

/// `throw e` depois de um `catch (Throwable e)`.
pub fn rethrow<T>(thrown: Thrown) -> VResult<T> {
    match thrown {
        Thrown::Error(error) => Err(error),
        Thrown::Panic(payload) => std::panic::resume_unwind(payload),
    }
}
