//! Telefone canônico do contato (F0 do plano `bot-por-contato-e-miniatura`).
//!
//! Um contato é chaveado pelo telefone em `oraculo_contato`. O mesmo número
//! chegava em formatos diferentes conforme a porta de entrada:
//!
//! - o webhook deriva do JID (`558897141275@s.whatsapp.net`): só dígitos, com
//!   DDI, às vezes **sem** o nono dígito do celular brasileiro (o WhatsApp
//!   manteve o número antigo no JID de muitos DDDs);
//! - o cadastro manual recebia o que o operador digitou ("(88) 99714-1275").
//!
//! Resultado: duas linhas para a mesma pessoa, e qualquer estado gravado no
//! contato (a IA ligada ou desligada, por exemplo) valia só para uma delas.
//!
//! Este módulo é a única fonte da regra. Três funções:
//!
//! - [`normalizar`]: o que o operador digitou → só dígitos com DDI;
//! - [`do_jid`]: o JID do provedor → a parte do usuário, sem aparelho nem grupo;
//! - [`variantes`]: os formatos equivalentes de um telefone (com e sem o nono
//!   dígito), para quem procura o contato no banco achar a linha que já existe
//!   em vez de criar outra.
//!
//! Trava (correção de 17/12/2026): [`canonico`] é a **única** porta de entrada
//! de telefone no sistema, com a origem explícita ([`Origem`]); [`validar`] é
//! o que o repositório confere antes de qualquer INSERT/UPDATE de telefone; e
//! [`chave`] é a forma de comparação (com o nono dígito) usada para achar
//! duplicados. O banco tem o espelho das duas últimas: o CHECK
//! `telefone_canonico` (migration 0067) e a função SQL `telefone_chave`.
//!
//! O formato gravado de uma linha antiga não é trocado entre "com" e "sem" o
//! nono dígito: as duas formas são o mesmo contato, e quem procura usa
//! [`variantes`]. O que a limpeza de 17/12/2026 reescreveu foi só o sufixo de
//! aparelho (`:NN`) e os duplicados.

/// Menor telefone aceito (número internacional curto com DDI).
pub const TAMANHO_MINIMO: usize = 8;
/// Maior telefone aceito (E.164: 15 dígitos com o DDI).
pub const TAMANHO_MAXIMO: usize = 15;

/// De onde o telefone veio — decide se falta o DDI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origem {
    /// Digitado por uma pessoa (cadastro, tela de ignorados, arquivo): pode
    /// ter máscara e pode faltar o `55`.
    Digitado,
    /// Veio do provedor de WhatsApp (JID ou o número já tirado dele): sempre
    /// com DDI. Prefixar `55` aqui criaria um número que não existe (um JID
    /// americano tem 11 dígitos).
    Provedor,
}

/// Por que um texto não é telefone canônico. A mensagem é a do erro que o
/// repositório devolve (sem o número: telefone é dado pessoal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroTelefone {
    Vazio,
    /// `…@g.us` ou o formato antigo de grupo (`5511…-1600000000`).
    Grupo,
    /// `…@lid`: identificador interno do WhatsApp, não é o número.
    Lid,
    /// Letras, `@broadcast`, `@newsletter`, caracteres que não são máscara.
    NaoEhTelefone,
    /// Dígitos de menos ou de mais.
    TamanhoInvalido,
    /// O texto tem algo além de dígitos (sufixo de aparelho, máscara, `+`):
    /// é o que [`validar`] recusa no repositório.
    NaoCanonico,
}

impl std::fmt::Display for ErroTelefone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let texto = match self {
            Self::Vazio => "telefone vazio",
            Self::Grupo => "o identificador é de um grupo, não de um telefone",
            Self::Lid => "o identificador é um LID do WhatsApp, não o número",
            Self::NaoEhTelefone => "o texto informado não é um telefone",
            Self::TamanhoInvalido => "telefone com quantidade de dígitos inválida",
            Self::NaoCanonico => {
                "telefone fora do formato canônico (só dígitos, com DDI, sem sufixo de aparelho)"
            }
        };
        f.write_str(texto)
    }
}

impl std::error::Error for ErroTelefone {}

/// **A** regra do telefone canônico: o que o sistema grava e compara.
///
/// - tira o servidor do JID (`@s.whatsapp.net`, `@c.us`) e recusa grupo
///   (`@g.us`, `5511…-1600000000`), LID (`@lid`), `@broadcast` e
///   `@newsletter`;
/// - tira o sufixo de aparelho (`:66`) e o de agente (`.0`) do JID
///   (`558899212422.0:3@s.whatsapp.net` → `558899212422`);
/// - fica só com os dígitos: o digitado pode ter máscara (`(88) 9 9921-2422`,
///   `+55`), mas letra recusa;
/// - número digitado nacional (DDD + 8 ou 9 dígitos) ganha o `55`; o do
///   provedor nunca ganha;
/// - o nono dígito **não** é posto nem tirado: as duas formas são o mesmo
///   contato ([`variantes`], [`chave`]) e cada linha fica na forma em que o
///   WhatsApp a conhece.
///
/// O resultado sempre passa em [`validar`].
pub fn canonico(bruto: &str, origem: Origem) -> Result<String, ErroTelefone> {
    let texto = bruto.trim();
    if texto.is_empty() {
        return Err(ErroTelefone::Vazio);
    }
    let (usuario, servidor) = match texto.split_once('@') {
        Some((u, s)) => (u, Some(s.trim().to_ascii_lowercase())),
        None => (texto, None),
    };
    match servidor.as_deref() {
        None | Some("s.whatsapp.net") | Some("c.us") => {}
        Some("g.us") => return Err(ErroTelefone::Grupo),
        Some("lid") => return Err(ErroTelefone::Lid),
        Some(_) => return Err(ErroTelefone::NaoEhTelefone),
    }
    // JID (tem servidor ou sufixo de aparelho): `usuario[.agente][:aparelho]`.
    let formato_jid = servidor.is_some() || usuario.contains(':');
    let digitos = if formato_jid {
        if usuario.contains('-') {
            return Err(ErroTelefone::Grupo);
        }
        let sem_aparelho = usuario.split(':').next().unwrap_or(usuario);
        let numero = sem_aparelho.split('.').next().unwrap_or(sem_aparelho);
        if numero.is_empty() || !numero.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ErroTelefone::NaoEhTelefone);
        }
        numero.to_string()
    } else {
        // Máscara aceita: espaço, parênteses, traço, ponto, barra e o `+`.
        if !usuario
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '(' | ')' | '-' | '.' | '/' | '+'))
        {
            return Err(ErroTelefone::NaoEhTelefone);
        }
        usuario.chars().filter(char::is_ascii_digit).collect()
    };
    let canonico = match (origem, formato_jid, digitos.len()) {
        (Origem::Digitado, false, 10 | 11) => format!("55{digitos}"),
        (Origem::Digitado, false, 12..=TAMANHO_MAXIMO) => digitos,
        (Origem::Digitado, false, _) => return Err(ErroTelefone::TamanhoInvalido),
        (_, _, TAMANHO_MINIMO..=TAMANHO_MAXIMO) => digitos,
        _ => return Err(ErroTelefone::TamanhoInvalido),
    };
    Ok(canonico)
}

/// A trava do repositório: `Ok` só para o telefone já canônico — só dígitos,
/// de [`TAMANHO_MINIMO`] a [`TAMANHO_MAXIMO`]. Quem grava telefone chama
/// isto antes do INSERT/UPDATE e devolve o erro em vez de gravar; o CHECK
/// `telefone_canonico` do banco é o mesmo teste, para o caminho que escapar.
pub fn validar(telefone: &str) -> Result<(), ErroTelefone> {
    if telefone.is_empty() {
        return Err(ErroTelefone::Vazio);
    }
    if !telefone.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ErroTelefone::NaoCanonico);
    }
    if !(TAMANHO_MINIMO..=TAMANHO_MAXIMO).contains(&telefone.len()) {
        return Err(ErroTelefone::TamanhoInvalido);
    }
    Ok(())
}

/// A forma de comparação: o celular brasileiro sempre com o nono dígito; o
/// resto como está. Dois telefones são o mesmo contato quando têm a mesma
/// chave. Espelho da função SQL `telefone_chave` (migration 0066), usada para
/// achar e impedir duplicados no banco.
pub fn chave(telefone: &str) -> String {
    variantes(telefone)
        .into_iter()
        .max_by_key(String::len)
        .unwrap_or_else(|| telefone.to_string())
}

/// `true` quando os dois telefones são o mesmo contato (com ou sem o nono
/// dígito).
pub fn mesmo_telefone(a: &str, b: &str) -> bool {
    chave(a) == chave(b)
}

/// Põe o telefone digitado no mesmo formato em que a ingestão o grava.
///
/// Atalho de [`canonico`] com [`Origem::Digitado`]: só dígitos, com DDI, sem
/// `+`. Número nacional (DDD + 8 ou 9 dígitos) ganha o `55`. `None` quando o
/// que sobrou não pode ser um telefone — inclusive o JID colado com sufixo de
/// aparelho, que antes virava um número de 14 dígitos que não existe.
pub fn normalizar(bruto: &str) -> Option<String> {
    canonico(bruto, Origem::Digitado).ok()
}

/// A parte do usuário de um JID do WhatsApp, como o webhook grava o telefone.
///
/// `5511999998888@s.whatsapp.net` → `5511999998888`. Tira o sufixo de aparelho
/// (`5511999998888:12@s.whatsapp.net`, que aparece em `participant` e em
/// eventos de presença), o de agente (`5511999998888.0:12@…`) e o sufixo de
/// grupo antigo (`5511…-1600000000@g.us`). Quem precisa saber se o JID é
/// mesmo um telefone usa [`canonico`] com [`Origem::Provedor`].
/// Sem `@`, devolve o texto como veio, com os mesmos cortes.
///
/// LID (`…@lid`) **não** é convertido em telefone aqui: quem tem o
/// `remoteJidAlt` escolhe o JID de telefone antes de chamar esta função.
pub fn do_jid(jid: &str) -> String {
    let usuario = jid.split('@').next().unwrap_or(jid);
    let sem_grupo = usuario.split('-').next().unwrap_or(usuario);
    let sem_aparelho = sem_grupo.split(':').next().unwrap_or(sem_grupo);
    // Sufixo de agente (`5511….0:3@s.whatsapp.net`): também não é o número.
    sem_aparelho
        .split('.')
        .next()
        .unwrap_or(sem_aparelho)
        .to_string()
}

/// Os formatos equivalentes de um telefone, o próprio primeiro.
///
/// Para celular brasileiro (`55` + DDD + número começando em 6–9), o mesmo
/// aparelho pode estar gravado com o nono dígito (`5588997141275`, 13 dígitos)
/// ou sem ele (`558897141275`, 12 dígitos) — o JID do WhatsApp usa um ou
/// outro conforme o DDD e a idade da conta, e o operador digita o número
/// atual, com o nove. A lista traz os dois, para a busca achar a linha que já
/// existe, qualquer que seja o formato em que ela foi gravada.
///
/// Fixo e número fora do Brasil têm uma forma só.
pub fn variantes(telefone: &str) -> Vec<String> {
    let mut lista = vec![telefone.to_string()];
    // Só 12 ou 13 dígitos podem ser `55` + DDD + celular; o resto (inclusive o
    // texto curto, que quebraria o `split_at`) fica com a forma única.
    if !matches!(telefone.len(), 12 | 13)
        || !telefone.chars().all(|c| c.is_ascii_digit())
        || !telefone.starts_with("55")
    {
        return lista;
    }
    let (prefixo, assinante) = telefone.split_at(4); // "55" + DDD
    let ddd_valido = prefixo[2..].chars().all(|c| c != '0');
    if !ddd_valido {
        return lista;
    }
    match assinante.len() {
        // Com o nono dígito: 9 + 8 dígitos de celular.
        9 if assinante.starts_with('9') && celular(&assinante[1..]) => {
            lista.push(format!("{prefixo}{}", &assinante[1..]));
        }
        // Sem o nono dígito: 8 dígitos de celular (fixo começa em 2–5).
        8 if celular(assinante) => {
            lista.push(format!("{prefixo}9{assinante}"));
        }
        _ => {}
    }
    lista
}

/// Oito dígitos de celular brasileiro: o primeiro entre 6 e 9.
fn celular(oito: &str) -> bool {
    oito.len() == 8 && matches!(oito.as_bytes()[0], b'6'..=b'9')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telefone_nacional_ganha_o_ddi() {
        assert_eq!(
            normalizar("(11) 99999-8888").as_deref(),
            Some("5511999998888")
        );
        assert_eq!(normalizar("11 3333-4444").as_deref(), Some("551133334444"));
    }

    #[test]
    fn telefone_com_ddi_nao_ganha_outro() {
        assert_eq!(
            normalizar("+55 11 99999-8888").as_deref(),
            Some("5511999998888")
        );
        assert_eq!(
            normalizar("5511999998888").as_deref(),
            Some("5511999998888")
        );
    }

    #[test]
    fn texto_que_nao_e_telefone_e_recusado() {
        assert_eq!(normalizar(""), None);
        assert_eq!(normalizar("99999"), None);
        assert_eq!(normalizar("Maria"), None);
        assert_eq!(normalizar("1234567890123456"), None);
    }

    #[test]
    fn jid_de_usuario_vira_so_os_digitos() {
        assert_eq!(do_jid("5511999998888@s.whatsapp.net"), "5511999998888");
        assert_eq!(do_jid("5511999998888:12@s.whatsapp.net"), "5511999998888");
        assert_eq!(do_jid("5511999998888-1600000000@g.us"), "5511999998888");
        assert_eq!(do_jid("5511999998888"), "5511999998888");
    }

    #[test]
    fn lid_nao_vira_telefone_por_aqui() {
        // A função só corta o sufixo; escolher o JID de telefone em vez do LID
        // é de quem tem o `remoteJidAlt`. O LID continua sendo o LID.
        assert_eq!(do_jid("123456789012345@lid"), "123456789012345");
        assert_eq!(variantes("123456789012345"), vec!["123456789012345"]);
    }

    #[test]
    fn cadastro_manual_e_jid_caem_no_mesmo_telefone() {
        // O aceite de F0: "(11) 99999-8888" e o JID do mesmo número.
        let manual = normalizar("(11) 99999-8888").unwrap();
        let webhook = do_jid("5511999998888@s.whatsapp.net");
        assert_eq!(manual, webhook);
    }

    #[test]
    fn celular_com_nono_digito_equivale_ao_jid_sem_ele() {
        // O caso real da dev: o JID de DDD 88 vem sem o nove; o operador digita com.
        let manual = normalizar("(88) 99714-1275").unwrap();
        let webhook = do_jid("558897141275@s.whatsapp.net");
        assert_ne!(manual, webhook);
        assert!(variantes(&manual).contains(&webhook));
        assert!(variantes(&webhook).contains(&manual));
        assert_eq!(variantes(&manual)[0], manual, "o próprio vem primeiro");
    }

    // --- A trava (17/12/2026): os casos reais da dev ---

    #[test]
    fn sufixo_de_aparelho_sai_e_vira_o_mesmo_telefone() {
        for origem in [Origem::Digitado, Origem::Provedor] {
            assert_eq!(
                canonico("558899212422:66", origem).as_deref(),
                Ok("558899212422"),
                "{origem:?}"
            );
        }
        assert_eq!(
            canonico("558899212422", Origem::Provedor).as_deref(),
            Ok("558899212422")
        );
        // Antes da trava, `normalizar` juntava os dígitos do aparelho.
        assert_eq!(
            normalizar("558899212422:66").as_deref(),
            Some("558899212422")
        );
    }

    #[test]
    fn jid_com_agente_e_aparelho_vira_o_numero() {
        assert_eq!(
            canonico("558899212422.0:3@s.whatsapp.net", Origem::Provedor).as_deref(),
            Ok("558899212422")
        );
        assert_eq!(do_jid("558899212422.0:3@s.whatsapp.net"), "558899212422");
        assert_eq!(
            canonico("5511999998888@c.us", Origem::Provedor).as_deref(),
            Ok("5511999998888")
        );
    }

    #[test]
    fn nono_digito_nao_e_posto_nem_tirado_mas_e_o_mesmo_contato() {
        assert_eq!(
            canonico("5588999212422", Origem::Provedor).as_deref(),
            Ok("5588999212422")
        );
        assert!(mesmo_telefone("558899212422", "5588999212422"));
        assert_eq!(chave("558899212422"), "5588999212422");
        assert_eq!(chave("5588999212422"), "5588999212422");
        assert_eq!(
            chave("551133334444"),
            "551133334444",
            "fixo não ganha o nove"
        );
        assert!(!mesmo_telefone("558899212422", "558899212423"));
    }

    #[test]
    fn lid_grupo_e_vazio_sao_recusados() {
        assert_eq!(
            canonico("123456789012345@lid", Origem::Provedor),
            Err(ErroTelefone::Lid)
        );
        assert_eq!(
            canonico("120363000000000000@g.us", Origem::Provedor),
            Err(ErroTelefone::Grupo)
        );
        assert_eq!(
            canonico("5511999998888-1600000000@g.us", Origem::Provedor),
            Err(ErroTelefone::Grupo)
        );
        assert_eq!(
            canonico("5511999998888-1600000000:2", Origem::Provedor),
            Err(ErroTelefone::Grupo)
        );
        assert_eq!(
            canonico("status@broadcast", Origem::Provedor),
            Err(ErroTelefone::NaoEhTelefone)
        );
        assert_eq!(canonico("", Origem::Digitado), Err(ErroTelefone::Vazio));
        assert_eq!(canonico("   ", Origem::Provedor), Err(ErroTelefone::Vazio));
    }

    #[test]
    fn digitado_ganha_ddi_e_provedor_nunca() {
        assert_eq!(
            canonico("(88) 9 9921-2422", Origem::Digitado).as_deref(),
            Ok("5588999212422")
        );
        assert_eq!(
            canonico("+55 88 9921-2422", Origem::Digitado).as_deref(),
            Ok("558899212422")
        );
        // JID americano: 11 dígitos com o DDI 1. O `55` o estragaria.
        assert_eq!(
            canonico("14155550123@s.whatsapp.net", Origem::Provedor).as_deref(),
            Ok("14155550123")
        );
        assert_eq!(
            canonico("14155550123", Origem::Provedor).as_deref(),
            Ok("14155550123")
        );
    }

    #[test]
    fn texto_e_tamanho_errado_sao_recusados() {
        assert_eq!(
            canonico("Maria", Origem::Digitado),
            Err(ErroTelefone::NaoEhTelefone)
        );
        assert_eq!(
            canonico("11 9999a-8888", Origem::Digitado),
            Err(ErroTelefone::NaoEhTelefone)
        );
        assert_eq!(
            canonico("99999", Origem::Digitado),
            Err(ErroTelefone::TamanhoInvalido)
        );
        assert_eq!(
            canonico("1234567890123456", Origem::Provedor),
            Err(ErroTelefone::TamanhoInvalido)
        );
        assert_eq!(
            canonico("abc:1", Origem::Provedor),
            Err(ErroTelefone::NaoEhTelefone)
        );
    }

    #[test]
    fn validar_aceita_so_o_canonico() {
        assert_eq!(validar("558899212422"), Ok(()));
        assert_eq!(validar("5588999212422"), Ok(()));
        assert_eq!(validar("558899212422:66"), Err(ErroTelefone::NaoCanonico));
        assert_eq!(
            validar("558899212422.0:3@s.whatsapp.net"),
            Err(ErroTelefone::NaoCanonico)
        );
        assert_eq!(validar("+5588999212422"), Err(ErroTelefone::NaoCanonico));
        assert_eq!(validar(""), Err(ErroTelefone::Vazio));
        assert_eq!(validar("1234567"), Err(ErroTelefone::TamanhoInvalido));
        assert_eq!(
            validar("1234567890123456"),
            Err(ErroTelefone::TamanhoInvalido)
        );
    }

    #[test]
    fn todo_canonico_passa_na_validacao() {
        for (bruto, origem) in [
            ("558899212422:66", Origem::Provedor),
            ("(11) 99999-8888", Origem::Digitado),
            ("14155550123@s.whatsapp.net", Origem::Provedor),
            ("558899212422.0:3@s.whatsapp.net", Origem::Provedor),
        ] {
            let c = canonico(bruto, origem).unwrap();
            assert_eq!(validar(&c), Ok(()), "{bruto}");
        }
    }

    #[test]
    fn mensagem_do_erro_nao_traz_o_numero() {
        let erro = canonico("558899212422@lid", Origem::Provedor).unwrap_err();
        assert!(!erro.to_string().contains("5588"));
        assert!(ErroTelefone::NaoCanonico.to_string().contains("canônico"));
    }

    #[test]
    fn fixo_e_numero_estrangeiro_tem_forma_unica() {
        assert_eq!(variantes("551133334444"), vec!["551133334444"]);
        assert_eq!(variantes("14155550123"), vec!["14155550123"]);
        // 13 dígitos que não começam com 9 depois do DDD não são celular com o nove.
        assert_eq!(variantes("5511899998888"), vec!["5511899998888"]);
        // DDD com zero não existe.
        assert_eq!(variantes("550199998888"), vec!["550199998888"]);
    }
}
