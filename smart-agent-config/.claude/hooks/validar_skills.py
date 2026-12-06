"""Validação da biblioteca única de skills e da configuração do roteador.

Roda no CI (job `agent-config`) e à mão:
`python3 .claude/hooks/validar_skills.py [--teto-payload N]` (no Windows, `py -3`).

Confere o que o roteador (`roteador.py`) assume sem verificar:
- todo `.context/skills/*/SKILL.md` tem `name` e `description` de uma linha
  (o parser de frontmatter do roteador não entende bloco YAML `>`/`|`);
- `skillSlug` (formato scaffold do dotcontext) ou `name` (formato simples) é
  igual ao nome da pasta;
- todo slug citado em `pares_concorrentes`, `skill_para_especialista`,
  `skills_manuais` e `fase_para_skill` existe;
- todo especialista de `skill_para_especialista` existe em
  `.context/agents/*.md` (`type: agent`) ou é `general-purpose`;
- não há cópias da biblioteca (`.claude/skills`, `.agents/skills`), que
  duplicariam o seletor;
- a skill `entrega-continua`, anexada pelo roteador, fica fora do Jev;
- o payload de descrições enviado ao Jev (soma das descrições elegíveis,
  truncadas como no roteador) cabe no teto.

Descrição elegível acima do truncamento do roteador vira aviso, não erro: o Jev
recebe só o começo dela.

Só biblioteca padrão; não chama rede nem grava nada.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import roteador as r  # noqa: E402

TETO_PAYLOAD_PADRAO = 2700
LIMITE_DESCRICAO = 400  # mesmo truncamento de `_criterios_choice` no roteador


def _slugs_da_config(config: dict) -> list[tuple[str, str]]:
    """(origem, slug) de toda skill citada na configuração."""
    citados = []
    for i, regra in enumerate(config.get("pares_concorrentes", [])):
        for slug in regra.get("par", []):
            citados.append((f"pares_concorrentes[{i}].par", slug))
        if regra.get("especializada"):
            citados.append((f"pares_concorrentes[{i}].especializada", regra["especializada"]))
    for slug in config.get("skill_para_especialista", {}):
        citados.append(("skill_para_especialista", slug))
    for slug in config.get("skills_manuais", []):
        citados.append(("skills_manuais", slug))
    for fase, slug in config.get("fase_para_skill", {}).items():
        citados.append((f"fase_para_skill.{fase}", slug))
    return citados


def _especialistas(dir_agentes: Path) -> set[str]:
    nomes = {"general-purpose"}
    for caminho in sorted(dir_agentes.glob("*.md")):
        meta = r._frontmatter(caminho)
        if meta.get("type") == "agent" and meta.get("name"):
            nomes.add(meta["name"])
    return nomes


def validar(
    dir_skills: Path,
    config: dict,
    dir_agentes: Path,
    raiz: Path,
    teto_payload: int = TETO_PAYLOAD_PADRAO,
) -> tuple[list[str], list[str], int]:
    """Devolve (erros, avisos, payload_do_jev)."""
    erros: list[str] = []
    avisos: list[str] = []
    descricoes: dict[str, str] = {}

    for caminho in sorted(dir_skills.glob("*/SKILL.md")):
        pasta = caminho.parent.name
        meta = r._frontmatter(caminho)
        descricao = meta.get("description", "")
        if not meta.get("name"):
            erros.append(f"{pasta}: frontmatter sem `name`")
        if not descricao:
            erros.append(f"{pasta}: frontmatter sem `description`")
        elif descricao[:1] in (">", "|"):
            erros.append(f"{pasta}: `description` em bloco YAML ({descricao[:1]}); use uma linha só")
        identificador = meta.get("skillSlug") or meta.get("name")
        if identificador and identificador != pasta:
            erros.append(f"{pasta}: `skillSlug`/`name` ({identificador}) diferente do nome da pasta")
        if descricao and descricao[:1] not in (">", "|"):
            descricoes[pasta] = descricao

    existentes = {p.parent.name for p in dir_skills.glob("*/SKILL.md")}
    for origem, slug in _slugs_da_config(config):
        if slug not in existentes:
            erros.append(f"roteador.config.json {origem}: skill `{slug}` não existe em {dir_skills.name}/")

    especialistas = _especialistas(dir_agentes)
    for slug, esp in config.get("skill_para_especialista", {}).items():
        if esp not in especialistas:
            erros.append(f"skill_para_especialista.{slug}: especialista `{esp}` não existe")

    for copia in (raiz / ".claude" / "skills", raiz / ".agents" / "skills"):
        if copia.exists():
            erros.append(f"cópia da biblioteca de skills encontrada: {copia} (a fonte única é .context/skills)")

    prefixos = tuple(config.get("skills_fora_do_jev_prefixos", []))
    # A skill de entrega contínua é anexada pelo roteador; se entrasse no Jev,
    # concorreria com a skill da tarefa.
    if r.SKILL_ENTREGA in descricoes and not r.SKILL_ENTREGA.startswith(prefixos):
        erros.append(
            f"{r.SKILL_ENTREGA}: precisa ficar fora do Jev (prefixo em skills_fora_do_jev_prefixos)"
        )
    elegiveis = {s: d for s, d in descricoes.items() if not s.startswith(prefixos)}
    for slug, descricao in sorted(elegiveis.items()):
        if len(descricao) > LIMITE_DESCRICAO:
            avisos.append(
                f"{slug}: descrição com {len(descricao)} caracteres; o Jev recebe só os {LIMITE_DESCRICAO} primeiros"
            )
    payload = sum(len(d[:LIMITE_DESCRICAO]) for d in elegiveis.values())
    if payload > teto_payload:
        erros.append(f"payload de descrições ao Jev com {payload} caracteres, acima do teto {teto_payload}")
    return erros, avisos, payload


def main(argv: list[str] | None = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="Valida a biblioteca de skills e a configuração do roteador.")
    parser.add_argument("--teto-payload", type=int, default=TETO_PAYLOAD_PADRAO)
    args = parser.parse_args(argv)
    config = json.loads(r.ARQ_CONFIG.read_text(encoding="utf-8"))
    erros, avisos, payload = validar(r.DIR_SKILLS, config, r.DIR_AGENTES, r.RAIZ, args.teto_payload)
    for aviso in avisos:
        print(f"aviso: {aviso}")
    for erro in erros:
        print(f"ERRO: {erro}")
    print(f"payload ao Jev: {payload} caracteres (teto {args.teto_payload})")
    if erros:
        print(f"{len(erros)} erro(s)")
        return 1
    print("biblioteca de skills ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
