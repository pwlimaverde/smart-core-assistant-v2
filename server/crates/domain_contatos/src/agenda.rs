//! A agenda que o WhatsApp sincronizou com a conexão → itens a importar
//! (plano 44, B1, regra B-D2).
//!
//! Só entram itens com nome da agenda (`FullName` ou `FirstName`) e JID de
//! telefone (`@s.whatsapp.net`). O resto é contado à parte:
//! - só nome de perfil (sem nome da agenda): desconhecido do dono;
//! - `@lid` com nome da agenda: o WhatsApp não informou o número;
//! - grupos, `@broadcast`, `@newsletter` e outros.

use crate::item::{arrumar_nome, ItemDeAgenda};

/// Um item como o provedor o devolve.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemBruto {
    pub jid: String,
    pub nome_completo: String,
    pub primeiro_nome: String,
    pub nome_de_perfil: String,
}

/// O resultado da filtragem.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgendaFiltrada {
    pub itens: Vec<ItemDeAgenda>,
    /// Itens sem nome da agenda (só o nome que a pessoa pôs no perfil, ou
    /// nenhum).
    pub so_nome_de_perfil: i64,
    /// `@lid` com nome da agenda: sem o número, não há contato.
    pub sem_telefone: i64,
    pub grupos_e_outros: i64,
}

/// Total de itens lidos e quantos viriam com nome da agenda e telefone — a
/// contagem barata do polling depois do pareamento (B-D12).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ContagemDaAgenda {
    pub com_nome_da_agenda: i64,
    pub total: i64,
}

/// O nome da agenda de um item: completo, ou o primeiro nome.
fn nome_da_agenda(item: &ItemBruto) -> String {
    let completo = arrumar_nome(&item.nome_completo);
    if completo.is_empty() {
        arrumar_nome(&item.primeiro_nome)
    } else {
        completo
    }
}

/// Filtra a agenda pela regra B-D2. O telefone sai canônico (só dígitos,
/// sem sufixo de aparelho); a deduplicação com e sem o nono dígito fica para
/// a classificação.
pub fn filtrar(brutos: &[ItemBruto]) -> AgendaFiltrada {
    let mut saida = AgendaFiltrada::default();
    for item in brutos {
        let jid = item.jid.trim();
        let telefone_pn = jid.strip_suffix("@s.whatsapp.net");
        let lid = jid.ends_with("@lid");
        if telefone_pn.is_none() && !lid {
            saida.grupos_e_outros += 1;
            continue;
        }
        let nome = nome_da_agenda(item);
        if nome.is_empty() {
            saida.so_nome_de_perfil += 1;
            continue;
        }
        let telefone = domain_whatsapp::telefone::do_jid(jid);
        let valido = telefone_pn.is_some()
            && (8..=15).contains(&telefone.len())
            && telefone.chars().all(|c| c.is_ascii_digit());
        if !valido {
            saida.sem_telefone += 1;
            continue;
        }
        saida.itens.push(ItemDeAgenda { telefone, nome });
    }
    saida
}

/// A contagem do polling: total lido e quantos entrariam.
pub fn contar(brutos: &[ItemBruto]) -> ContagemDaAgenda {
    ContagemDaAgenda {
        com_nome_da_agenda: i64::try_from(filtrar(brutos).itens.len()).unwrap_or(i64::MAX),
        total: i64::try_from(brutos.len()).unwrap_or(i64::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bruto(jid: &str, completo: &str, primeiro: &str, perfil: &str) -> ItemBruto {
        ItemBruto {
            jid: jid.into(),
            nome_completo: completo.into(),
            primeiro_nome: primeiro.into(),
            nome_de_perfil: perfil.into(),
        }
    }

    #[test]
    fn filtra_pela_regra_b_d2() {
        let brutos = [
            // Telefone com nome completo: entra.
            bruto(
                "5500000000001@s.whatsapp.net",
                "Ana  Souza",
                "Ana",
                "Aninha",
            ),
            // Só o primeiro nome: entra com ele.
            bruto("5500000000002@s.whatsapp.net", "", "Bia", ""),
            // Sufixo de aparelho é tirado.
            bruto("5500000000003:12@s.whatsapp.net", "Caio", "", ""),
            // Só nome de perfil: fora.
            bruto("5500000000004@s.whatsapp.net", "", "", "Perfil"),
            // LID com nome da agenda: sem telefone.
            bruto("100000000000001@lid", "Dora", "", ""),
            // LID sem nome da agenda: só perfil.
            bruto("100000000000002@lid", "", "", "Edu"),
            // Grupo, broadcast e newsletter.
            bruto("120363000000000001@g.us", "Grupo", "", ""),
            bruto("status@broadcast", "", "", ""),
            bruto("120363000000000002@newsletter", "Canal", "", ""),
        ];
        let f = filtrar(&brutos);
        assert_eq!(
            f.itens,
            vec![
                ItemDeAgenda {
                    telefone: "5500000000001".into(),
                    nome: "Ana Souza".into()
                },
                ItemDeAgenda {
                    telefone: "5500000000002".into(),
                    nome: "Bia".into()
                },
                ItemDeAgenda {
                    telefone: "5500000000003".into(),
                    nome: "Caio".into()
                },
            ]
        );
        assert_eq!(f.so_nome_de_perfil, 2);
        assert_eq!(f.sem_telefone, 1);
        assert_eq!(f.grupos_e_outros, 3);
        assert_eq!(
            contar(&brutos),
            ContagemDaAgenda {
                com_nome_da_agenda: 3,
                total: 9
            }
        );
    }
}
