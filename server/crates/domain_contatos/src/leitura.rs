//! O resultado da leitura de um arquivo e o coletor comum ao vCard e ao CSV.

use crate::item::{arrumar_nome, ItemDeAgenda, NumeroDeAgenda};
use crate::{numero, telefone_br, texto};

/// Quantos erros de linha voltam para a tela; o total vem à parte.
pub const MAXIMO_DE_ERROS: usize = 50;

/// Quantos exemplos de nome com acento quebrado voltam para a tela (D-D9).
pub const MAXIMO_DE_EXEMPLOS: usize = 3;

/// Uma linha que não virou contato: número da linha e motivo fixo. Nunca o
/// conteúdo da linha (dado de terceiro).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErroDeLinha {
    pub linha: u32,
    pub motivo: &'static str,
}

/// O que se leu do arquivo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Leitura {
    /// Um item por contato, com os números válidos e distintos dele (com e sem
    /// o nono dígito contam como o mesmo), na ordem do arquivo.
    pub itens: Vec<ItemDeAgenda>,
    /// Contatos (cartões vCard ou linhas de dados do CSV) lidos.
    pub registros: u32,
    /// Registros sem nenhum telefone válido: não entram.
    pub sem_telefone: u32,
    /// Números repetidos no próprio arquivo: fica a primeira ocorrência.
    pub duplicados: u32,
    /// Propriedades de vCard desconhecidas, ignoradas (aviso).
    pub campos_desconhecidos: u32,
    /// Nomes que parecem ter acento quebrado (aviso).
    pub acentos_suspeitos: u32,
    /// Até três exemplos desses nomes, só para a tela de quem enviou.
    pub exemplos_acentos: Vec<String>,
    /// Até [`MAXIMO_DE_ERROS`] erros de linha.
    pub erros: Vec<ErroDeLinha>,
    pub total_erros: u32,
}

impl Leitura {
    /// Quantos números o arquivo gerou.
    pub fn numeros(&self) -> usize {
        self.itens.iter().map(|i| i.numeros.len()).sum()
    }
}

/// Um telefone como veio na fonte.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NumeroBruto {
    pub(crate) texto: String,
    /// `None` = a fonte não disse o tipo.
    pub(crate) rotulo: Option<&'static str>,
    pub(crate) preferido: bool,
}

/// Junta os registros lidos, com a deduplicação pelo número canônico.
#[derive(Debug, Default)]
pub(crate) struct Coletor {
    leitura: Leitura,
    /// Todas as formas (com e sem o nono dígito) dos números já aceitos, e a
    /// posição do item em `leitura.itens`.
    vistos: std::collections::HashMap<String, usize>,
}

impl Coletor {
    pub(crate) fn erro(&mut self, linha: u32, motivo: &'static str) {
        self.leitura.total_erros += 1;
        if self.leitura.erros.len() < MAXIMO_DE_ERROS {
            self.leitura.erros.push(ErroDeLinha { linha, motivo });
        }
    }

    pub(crate) fn campo_desconhecido(&mut self) {
        self.leitura.campos_desconhecidos += 1;
    }

    /// Um contato do arquivo: nome e os telefones como vieram.
    ///
    /// Vira um item com todos os números válidos e distintos. Número que já
    /// veio em outro contato do arquivo conta como duplicado e fica com o
    /// primeiro; se aquele não tinha nome e este tem, o nome é aproveitado
    /// ("fica a primeira ocorrência com nome", B-D3 linha 2).
    pub(crate) fn registro(&mut self, linha: u32, nome: &str, telefones: &[NumeroBruto]) {
        self.leitura.registros += 1;
        let nome = arrumar_nome(nome);
        if texto::acento_suspeito(&nome) {
            self.leitura.acentos_suspeitos += 1;
            if self.leitura.exemplos_acentos.len() < MAXIMO_DE_EXEMPLOS {
                self.leitura.exemplos_acentos.push(nome.clone());
            }
        }
        let validos: Vec<NumeroDeAgenda> = telefones
            .iter()
            .filter_map(|t| {
                telefone_br::do_texto(&t.texto).map(|telefone| NumeroDeAgenda {
                    rotulo: t
                        .rotulo
                        .unwrap_or_else(|| numero::rotulo_pela_forma(&telefone)),
                    telefone,
                    preferido: t.preferido,
                })
            })
            .collect();
        if validos.is_empty() {
            self.leitura.sem_telefone += 1;
            let motivo = if telefones.iter().any(|t| !t.texto.trim().is_empty()) {
                "telefone inválido"
            } else {
                "sem telefone"
            };
            self.erro(linha, motivo);
            return;
        }
        let deste = self.leitura.itens.len();
        let mut numeros: Vec<NumeroDeAgenda> = Vec::with_capacity(validos.len());
        for numero in validos {
            let formas = domain_whatsapp::telefone::variantes(&numero.telefone);
            let visto = formas.iter().find_map(|f| self.vistos.get(f)).copied();
            match visto {
                // O mesmo número duas vezes no mesmo cartão não é duplicata do
                // arquivo: é o mesmo dado repetido (TEL;CELL e TEL;WORK iguais).
                Some(pos) if pos == deste => {}
                Some(pos) => {
                    self.leitura.duplicados += 1;
                    let item = &mut self.leitura.itens[pos];
                    if item.nome.is_empty() && !nome.is_empty() {
                        item.nome = nome.clone();
                    }
                }
                None => {
                    for f in formas {
                        self.vistos.insert(f, deste);
                    }
                    numeros.push(numero);
                }
            }
        }
        if !numeros.is_empty() {
            self.leitura.itens.push(ItemDeAgenda { nome, numeros });
        }
    }

    pub(crate) fn concluir(self) -> Leitura {
        self.leitura
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tels(v: &[&str]) -> Vec<NumeroBruto> {
        v.iter()
            .map(|s| NumeroBruto {
                texto: s.to_string(),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn varios_numeros_ficam_no_mesmo_item() {
        let mut c = Coletor::default();
        c.registro(1, "Ana", &tels(&["(11) 90000-0001", "11 3000-0002"]));
        let l = c.concluir();
        assert_eq!(l.registros, 1);
        assert_eq!(l.itens.len(), 1);
        assert_eq!(l.numeros(), 2);
        assert_eq!(l.itens[0].nome, "Ana");
        assert_eq!(l.itens[0].numeros[0].rotulo, "celular");
        assert_eq!(l.itens[0].numeros[1].rotulo, "outro");
    }

    #[test]
    fn numero_de_outro_cartao_fica_com_o_primeiro() {
        let mut c = Coletor::default();
        c.registro(1, "Ana", &tels(&["11987650001"]));
        c.registro(5, "Ana Trabalho", &tels(&["11987650001", "11987650002"]));
        let l = c.concluir();
        assert_eq!(l.duplicados, 1);
        assert_eq!(l.itens.len(), 2);
        assert_eq!(l.itens[1].numeros.len(), 1);
        assert_eq!(l.itens[1].numeros[0].telefone, "5511987650002");
    }

    #[test]
    fn duplicado_com_e_sem_nono_digito() {
        let mut c = Coletor::default();
        c.registro(1, "", &tels(&["5511987650001"]));
        c.registro(5, "Ana", &tels(&["551187650001"]));
        let l = c.concluir();
        assert_eq!(l.itens.len(), 1);
        assert_eq!(l.duplicados, 1);
        // A primeira ocorrência fica, e ganha o nome que faltava.
        assert_eq!(l.itens[0].numeros[0].telefone, "5511987650001");
        assert_eq!(l.itens[0].nome, "Ana");
    }

    #[test]
    fn mesmo_numero_no_mesmo_cartao_nao_e_duplicado() {
        let mut c = Coletor::default();
        c.registro(1, "Ana", &tels(&["11987650001", "+55 11 8765-0001"]));
        let l = c.concluir();
        assert_eq!(l.itens.len(), 1);
        assert_eq!(l.numeros(), 1);
        assert_eq!(l.duplicados, 0);
    }

    #[test]
    fn sem_telefone_valido_vira_erro_de_linha_sem_conteudo() {
        let mut c = Coletor::default();
        c.registro(3, "Ana", &tels(&["123"]));
        c.registro(7, "Bia", &[]);
        let l = c.concluir();
        assert_eq!(l.sem_telefone, 2);
        assert_eq!(
            l.erros,
            vec![
                ErroDeLinha {
                    linha: 3,
                    motivo: "telefone inválido"
                },
                ErroDeLinha {
                    linha: 7,
                    motivo: "sem telefone"
                },
            ]
        );
    }

    #[test]
    fn erros_param_no_limite_mas_o_total_conta_todos() {
        let mut c = Coletor::default();
        for i in 0..60 {
            c.registro(i, "x", &[]);
        }
        let l = c.concluir();
        assert_eq!(l.erros.len(), MAXIMO_DE_ERROS);
        assert_eq!(l.total_erros, 60);
    }

    #[test]
    fn acento_suspeito_conta_e_guarda_tres_exemplos() {
        let mut c = Coletor::default();
        for (i, nome) in ["JoÃ£o", "JosÃ©", "ConceiÃ§Ã£o", "MÃ¡rio"]
            .iter()
            .enumerate()
        {
            c.registro(i as u32, nome, &tels(&[&format!("119000000{i:02}")]));
        }
        let l = c.concluir();
        assert_eq!(l.acentos_suspeitos, 4);
        assert_eq!(l.exemplos_acentos.len(), 3);
    }
}
