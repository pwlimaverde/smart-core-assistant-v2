"""Gera `.claude/commands/<slug>.md` para as skills de uso manual.

A biblioteca única é `.context/skills/`. Os stubs só apontam para ela, com
`disable-model-invocation: true` (o modelo não vê a lista; o `/slug` continua
funcionando para o usuário). Nunca edite os stubs à mão: rode este script.

Uso: python3 .claude/hooks/gerar_stubs_skills.py [--check]   (no Windows, `py -3`)

`--check` não grava nada: compara os stubs esperados com `.claude/commands/` e
sai com 1 se algum estiver diferente, faltando ou órfão (usado no CI).
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from roteador import ARQ_CONFIG, CLAUDE_DIR, DIR_SKILLS, _frontmatter  # noqa: E402

DIR_COMANDOS = CLAUDE_DIR / "commands"
MARCA_GERADO = "<!-- gerado por .claude/hooks/gerar_stubs_skills.py; não editar -->"


def _yaml_str(texto: str) -> str:
    return json.dumps(texto, ensure_ascii=False)


def stub(slug: str, descricao: str) -> str:
    return "\n".join(
        [
            "---",
            f"description: {_yaml_str(descricao if len(descricao) <= 250 else descricao[:247].rstrip() + '…')}",
            "disable-model-invocation: true",
            "argument-hint: [detalhes opcionais]",
            "---",
            MARCA_GERADO,
            f"<!-- stub-skill:{slug} -->",
            "",
            f"Leia e siga a skill `.context/skills/{slug}/SKILL.md` (biblioteca única de skills).",
            "Skills referenciadas por ela estão em `.context/skills/<outra>/SKILL.md` "
            "(ou via MCP dotcontext `skill getContent`).",
            "",
            "Detalhes do usuário: $ARGUMENTS",
            "",
        ]
    )


def esperados(config: dict) -> dict[str, str]:
    """Nome do arquivo -> conteúdo de cada stub que deve existir."""
    stubs = {}
    for slug in config["skills_manuais"]:
        meta = _frontmatter(DIR_SKILLS / slug / "SKILL.md")
        if not meta.get("description"):
            print(f"AVISO: skill {slug} sem SKILL.md/description na biblioteca", file=sys.stderr)
            continue
        stubs[f"{slug}.md"] = stub(slug, meta["description"])
    return stubs


def orfaos(gerados: set[str]) -> list[Path]:
    """Stubs gerados antes que saíram da lista (só os que têm a marca do gerador)."""
    return [
        arq
        for arq in sorted(DIR_COMANDOS.glob("*.md"))
        if arq.name not in gerados and MARCA_GERADO in arq.read_text(encoding="utf-8")
    ]


def checar(config: dict) -> list[str]:
    """Diferenças entre os stubs esperados e os gravados (vazia = em sincronia)."""
    problemas = []
    stubs = esperados(config)
    for nome, conteudo in stubs.items():
        arq = DIR_COMANDOS / nome
        if not arq.exists():
            problemas.append(f"falta o stub {nome}")
        elif arq.read_text(encoding="utf-8") != conteudo:
            problemas.append(f"stub {nome} desatualizado")
    problemas += [f"stub órfão {arq.name}" for arq in orfaos(set(stubs))]
    return problemas


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    config = json.loads(ARQ_CONFIG.read_text(encoding="utf-8"))
    if "--check" in argv:
        problemas = checar(config)
        for linha in problemas:
            print(f"ERRO: {linha}")
        if problemas:
            print("rode `python3 .claude/hooks/gerar_stubs_skills.py` e comite os stubs")
            return 1
        print("stubs em sincronia")
        return 0
    DIR_COMANDOS.mkdir(parents=True, exist_ok=True)
    stubs = esperados(config)
    for nome, conteudo in stubs.items():
        (DIR_COMANDOS / nome).write_text(conteudo, encoding="utf-8")
    for arq in orfaos(set(stubs)):
        arq.unlink()
        print(f"removido stub órfão: {arq.name}")
    print(f"{len(stubs)} stubs gerados em {DIR_COMANDOS}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
