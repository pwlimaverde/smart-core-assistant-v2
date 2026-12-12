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
//! O banco **não** é reescrito: o formato gravado de cada linha continua o que
//! era. Reescrever juntaria contatos duplicados, o que é outro plano.

/// Põe o telefone digitado no mesmo formato em que a ingestão o grava.
///
/// Só dígitos, com DDI, sem `+`. Número nacional (DDD + 8 ou 9 dígitos) ganha o
/// `55`: é a mesma suposição da v1, e a única possível — quem digita
/// "11 99999-8888" não está informando país nenhum. Número que já veio com DDI
/// não é tocado: prefixar de novo criaria um número que não existe.
///
/// `None` quando o que sobrou não pode ser um telefone.
pub fn normalizar(bruto: &str) -> Option<String> {
    let digitos: String = bruto.chars().filter(char::is_ascii_digit).collect();
    match digitos.len() {
        10 | 11 => Some(format!("55{digitos}")),
        12..=15 => Some(digitos),
        _ => None,
    }
}

/// A parte do usuário de um JID do WhatsApp, como o webhook grava o telefone.
///
/// `5511999998888@s.whatsapp.net` → `5511999998888`. Tira o sufixo de aparelho
/// (`5511999998888:12@s.whatsapp.net`, que aparece em `participant` e em
/// eventos de presença) e o sufixo de grupo antigo (`5511…-1600000000@g.us`).
/// Sem `@`, devolve o texto como veio, com os mesmos cortes.
///
/// LID (`…@lid`) **não** é convertido em telefone aqui: quem tem o
/// `remoteJidAlt` escolhe o JID de telefone antes de chamar esta função.
pub fn do_jid(jid: &str) -> String {
    let usuario = jid.split('@').next().unwrap_or(jid);
    let sem_grupo = usuario.split('-').next().unwrap_or(usuario);
    sem_grupo.split(':').next().unwrap_or(sem_grupo).to_string()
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
