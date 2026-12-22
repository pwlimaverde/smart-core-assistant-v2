//! Junção de dois contatos da mesma pessoa (plano 47, F5), sem I/O.
//!
//! O contato **principal** fica; o **unido** sai e o que era dele passa ao
//! principal. Aqui está o que se decide sobre os campos do cadastro: o que
//! conflita, o que resulta e o que volta ao desfazer. Números, e-mails,
//! empresas e conversas são linhas, movidas pelo repositório.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Dias em que a junção pode ser desfeita (D14).
pub const DIAS_PARA_DESFAZER: i32 = 30;

/// De qual dos dois contatos vem o valor de um campo em conflito.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lado {
    Principal,
    Unido,
}

/// Campos em que dois valores diferentes pedem escolha.
pub const CAMPOS_COM_ESCOLHA: [&str; 4] = ["nome", "cargo", "setor", "segmento"];

/// O lado escolhido em cada campo. Campo ausente vale o do principal.
pub type Escolhas = BTreeMap<String, Lado>;

/// Os campos do cadastro que a junção combina.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ficha {
    pub nome: Option<String>,
    pub nome_perfil: Option<String>,
    pub cargo: Option<String>,
    pub setor: Option<String>,
    pub segmento: Option<String>,
    pub observacoes: Option<String>,
    pub ia_ativa: bool,
    pub ativo: bool,
    pub foto: Option<String>,
    pub foto_origem: Option<String>,
    /// Campos preenchidos pela IA (nomes das colunas).
    pub campos_pela_ia: Vec<String>,
}

/// Um campo com valores diferentes nos dois contatos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conflito {
    pub campo: &'static str,
    pub do_principal: String,
    pub do_unido: String,
}

fn limpo(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

impl Ficha {
    fn campo(&self, nome: &str) -> &Option<String> {
        match nome {
            "nome" => &self.nome,
            "cargo" => &self.cargo,
            "setor" => &self.setor,
            _ => &self.segmento,
        }
    }

    fn campo_mut(&mut self, nome: &str) -> &mut Option<String> {
        match nome {
            "nome" => &mut self.nome,
            "cargo" => &mut self.cargo,
            "setor" => &mut self.setor,
            _ => &mut self.segmento,
        }
    }

    /// Faz a marca de "preenchido pela IA" acompanhar o valor.
    fn copiar_marca(&mut self, de: &Ficha, coluna: &str) {
        let tem = |f: &Ficha| f.campos_pela_ia.iter().any(|c| c == coluna);
        match (tem(self), tem(de)) {
            (false, true) => self.campos_pela_ia.push(coluna.to_string()),
            (true, false) => self.campos_pela_ia.retain(|c| c != coluna),
            // Já está certa: mexer só mudaria a ordem.
            _ => {}
        }
    }
}

/// O que a pessoa precisa escolher: só os campos preenchidos nos dois lados com
/// valores diferentes.
pub fn conflitos(principal: &Ficha, unido: &Ficha) -> Vec<Conflito> {
    CAMPOS_COM_ESCOLHA
        .into_iter()
        .filter_map(|campo| {
            let (p, u) = (limpo(principal.campo(campo))?, limpo(unido.campo(campo))?);
            (p != u).then(|| Conflito {
                campo,
                do_principal: p.to_string(),
                do_unido: u.to_string(),
            })
        })
        .collect()
}

/// A ficha que resulta da junção. `data` vai no separador das observações.
///
/// IA diferente nos dois fica desligada (D20): o erro mais seguro é o robô
/// calado.
pub fn unir(principal: &Ficha, unido: &Ficha, escolhas: &Escolhas, data: &str) -> Ficha {
    let mut r = principal.clone();
    for campo in CAMPOS_COM_ESCOLHA {
        let (p, u) = (limpo(principal.campo(campo)), limpo(unido.campo(campo)));
        let vem_do_unido = match (p, u) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some(p), Some(u)) => p != u && escolhas.get(campo) == Some(&Lado::Unido),
        };
        if vem_do_unido {
            *r.campo_mut(campo) = unido.campo(campo).clone();
            r.copiar_marca(unido, campo);
        }
    }
    match (limpo(&principal.observacoes), limpo(&unido.observacoes)) {
        (None, Some(_)) => {
            r.observacoes = unido.observacoes.clone();
            r.copiar_marca(unido, "observacoes");
        }
        (Some(p), Some(u)) if p != u => {
            r.observacoes = Some(format!("{p}\n\n--- Junção de contatos em {data} ---\n{u}"));
        }
        _ => {}
    }
    if limpo(&principal.nome_perfil).is_none() {
        r.nome_perfil = unido.nome_perfil.clone();
    }
    if limpo(&principal.foto).is_none() {
        r.foto = unido.foto.clone();
        r.foto_origem = unido.foto_origem.clone();
    }
    r.ia_ativa = principal.ia_ativa && unido.ia_ativa;
    r.ativo = principal.ativo || unido.ativo;
    r
}

/// O principal ao desfazer: volta ao que era em cada campo que ninguém mexeu
/// desde a junção. Devolve também os campos editados depois, que ficam como
/// estão (só os que a pessoa vê e edita).
pub fn reverter(antes: &Ficha, depois: &Ficha, atual: &Ficha) -> (Ficha, Vec<&'static str>) {
    let mut r = atual.clone();
    let mut mantidos = Vec::new();
    for campo in CAMPOS_COM_ESCOLHA {
        if atual.campo(campo) == depois.campo(campo) {
            *r.campo_mut(campo) = antes.campo(campo).clone();
            r.copiar_marca(antes, campo);
        } else {
            mantidos.push(campo);
        }
    }
    if atual.observacoes == depois.observacoes {
        r.observacoes = antes.observacoes.clone();
        r.copiar_marca(antes, "observacoes");
    } else {
        mantidos.push("observacoes");
    }
    if atual.ia_ativa == depois.ia_ativa {
        r.ia_ativa = antes.ia_ativa;
    } else {
        mantidos.push("ia_ativa");
    }
    if atual.ativo == depois.ativo {
        r.ativo = antes.ativo;
    }
    if atual.nome_perfil == depois.nome_perfil {
        r.nome_perfil = antes.nome_perfil.clone();
    }
    if atual.foto == depois.foto {
        r.foto = antes.foto.clone();
        r.foto_origem = antes.foto_origem.clone();
    }
    (r, mantidos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &str) -> Option<String> {
        Some(v.to_string())
    }

    fn ana() -> Ficha {
        Ficha {
            nome: t("Ana Exemplo"),
            cargo: t("Compradora"),
            observacoes: t("Prefere manhã"),
            ia_ativa: true,
            ativo: true,
            campos_pela_ia: vec!["cargo".into(), "email".into()],
            ..Default::default()
        }
    }

    fn ana_trabalho() -> Ficha {
        Ficha {
            nome: t("Ana Trabalho"),
            cargo: t(" Compradora "),
            setor: t("Compras"),
            observacoes: t("Paga no boleto"),
            foto: t("contatos/2.jpg"),
            ia_ativa: false,
            ativo: true,
            campos_pela_ia: vec!["setor".into()],
            ..Default::default()
        }
    }

    #[test]
    fn so_valor_preenchido_e_diferente_e_conflito() {
        let c = conflitos(&ana(), &ana_trabalho());
        assert_eq!(c.len(), 1);
        assert_eq!(
            (c[0].campo, c[0].do_unido.as_str()),
            ("nome", "Ana Trabalho")
        );
        assert!(conflitos(&Ficha::default(), &ana()).is_empty());
    }

    #[test]
    fn sem_escolha_vale_o_principal_e_nada_se_perde() {
        let r = unir(&ana(), &ana_trabalho(), &Escolhas::new(), "22/12/2026");
        assert_eq!(r.nome, t("Ana Exemplo"));
        assert_eq!(r.setor, t("Compras"));
        assert_eq!(
            r.observacoes,
            t("Prefere manhã\n\n--- Junção de contatos em 22/12/2026 ---\nPaga no boleto")
        );
        assert_eq!(r.foto, t("contatos/2.jpg"));
        assert!(!r.ia_ativa, "IA diferente fica desligada");
        // A marca da IA acompanha o valor; a do e-mail é do gatilho.
        assert_eq!(r.campos_pela_ia, ["cargo", "email", "setor"]);
    }

    #[test]
    fn a_escolha_vale_so_no_conflito() {
        let escolhas = Escolhas::from([
            ("nome".to_string(), Lado::Unido),
            ("cargo".to_string(), Lado::Unido),
        ]);
        let r = unir(&ana(), &ana_trabalho(), &escolhas, "22/12/2026");
        assert_eq!(r.nome, t("Ana Trabalho"));
        assert_eq!(r.cargo, t("Compradora"));
    }

    #[test]
    fn mesma_observacao_nao_se_repete() {
        let r = unir(&ana(), &ana(), &Escolhas::new(), "22/12/2026");
        assert_eq!(r, ana());
    }

    #[test]
    fn desfazer_volta_ao_original_e_respeita_a_edicao() {
        let depois = unir(&ana(), &ana_trabalho(), &Escolhas::new(), "22/12/2026");
        let (r, mantidos) = reverter(&ana(), &depois, &depois);
        assert_eq!(r, ana());
        assert!(mantidos.is_empty());

        let mut editada = depois.clone();
        editada.cargo = t("Gerente");
        editada.ia_ativa = true;
        let (r, mantidos) = reverter(&ana(), &depois, &editada);
        assert_eq!(r.cargo, t("Gerente"));
        assert!(r.ia_ativa);
        assert_eq!(r.setor, None);
        assert_eq!(mantidos, ["cargo", "ia_ativa"]);
    }
}
