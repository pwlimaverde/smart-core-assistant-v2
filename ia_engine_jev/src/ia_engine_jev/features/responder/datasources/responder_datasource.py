"""Datasource da feature Responder: LLM (structured output) + embeddings.

Gera a resposta via `ChatPromptTemplate` em LCEL 1.x (prompts em português) e
calcula os vetores da pergunta/resposta/treinamento para o score do usecase.
Um output fora do contrato lança `LlmOutputInesperadoException` — traduzida
pelo repositório.
"""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from datetime import datetime

from langchain_core.embeddings import Embeddings
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import SystemMessage
from langchain_core.prompts import ChatPromptTemplate, MessagesPlaceholder
from loguru import logger
from py_return_success_or_error import DataSource

from ia_engine_jev.domain.models import LlmProviderSpec, RespostaBot
from ia_engine_jev.features.responder.domain.models import ResponderData
from ia_engine_jev.features.responder.domain.parameters import (
    CampoColetado,
    CampoPendente,
    ResponderParameters,
)
from ia_engine_jev.llm.consumo import registrar_embedding
from ia_engine_jev.llm.errors import LlmOutputInesperadoException
from ia_engine_jev.llm.falha_provedor import contando_falhas, status_http
from ia_engine_jev.shared.history import to_lc_messages
from ia_engine_jev.shared.mascara import mascarar

ChatModelFactory = Callable[[LlmProviderSpec], BaseChatModel]
EmbeddingsFactory = Callable[[LlmProviderSpec], Embeddings]
_Vetor = tuple[float, ...] | None
# Só medem uma resposta pronta: não podem atrasá-la.
_PRAZO_DOS_VETORES_S = 3.0


class ResponderDataSource(DataSource[ResponderData, ResponderParameters]):
    """Chamada ao LLM + geração dos vetores de similaridade."""

    def __init__(
        self,
        *,
        chat_model_factory: ChatModelFactory,
        embeddings_factory: EmbeddingsFactory,
    ) -> None:
        self._chat_model_factory = chat_model_factory
        self._embeddings_factory = embeddings_factory

    async def __call__(self, parameters: ResponderParameters) -> ResponderData:
        llm = self._chat_model_factory(parameters.llm)

        system_prompt = _build_system_prompt(parameters)
        # Mensagem pronta, e não template: chaves no texto da empresa (JSON de
        # exemplo, trecho da base) não são variáveis.
        prompt = ChatPromptTemplate.from_messages(
            [
                SystemMessage(system_prompt),
                MessagesPlaceholder(variable_name="chat_history"),
                ("user", "{input}"),
            ]
        )
        chain = prompt | llm.with_structured_output(RespostaBot)
        result = await chain.ainvoke(
            {
                "chat_history": to_lc_messages(parameters.historico),
                "input": parameters.mensagem,
            }
        )

        if isinstance(result, RespostaBot):
            resposta = result
        elif isinstance(result, dict):
            resposta = RespostaBot.model_validate(result)
        else:
            raise LlmOutputInesperadoException(
                "LLM retornou tipo inesperado na geração de resposta"
            )

        response_text = str(resposta.resposta_texto).strip()
        message_vec, response_vec, training_vec = await self._vetores(
            parameters, response_text
        )
        return ResponderData(
            resposta=resposta,
            message_vec=message_vec,
            response_vec=response_vec,
            training_vec=training_vec,
        )

    async def _vetores(
        self, parameters: ResponderParameters, resposta: str
    ) -> tuple[_Vetor, _Vetor, _Vetor]:
        """Vetores da pergunta, da resposta e do treinamento (se houver).

        Melhor esforço: eles só medem uma resposta que já está pronta, e perder
        a medida não justifica deixar o cliente sem resposta. Os textos do cliente
        vão sem telefone nem documento.
        """
        treinamento = parameters.dados_treinamento
        try:
            embeddings = self._embeddings_factory(parameters.embeddings_provider)
            training_vec: list[float] | None = None
            textos = [mascarar(parameters.mensagem).texto, mascarar(resposta).texto]
            with contando_falhas(parameters.embeddings_provider.provider):
                async with asyncio.timeout(_PRAZO_DOS_VETORES_S):
                    message_vec = await embeddings.aembed_query(textos[0])
                    response_vec = await embeddings.aembed_query(textos[1])
                    if treinamento and treinamento.strip():
                        training_vec = await embeddings.aembed_query(treinamento)
                        textos.append(treinamento)
            registrar_embedding(parameters.embeddings_provider, textos)
        except Exception as exc:  # noqa: BLE001 — a resposta vale sem o score
            # Só o tipo e o status: a mensagem do provedor pode citar a conversa.
            logger.warning(
                "embedding do score falhou; usando a confiança da LLM",
                error_code=type(exc).__name__,
                http_status=status_http(exc),
            )
            return None, None, None
        return (
            tuple(message_vec),
            tuple(response_vec),
            tuple(training_vec) if training_vec is not None else None,
        )


# Chaves de override (migration 0026); o texto no código é o default.
CHAVE_REGRAS_RESPOSTA = "PROMPT_REGRAS_RESPOSTA"
CHAVE_REGRAS_TRANSFERENCIA = "PROMPT_REGRAS_TRANSFERENCIA"

_REGRAS_PADRAO = (
    "### Regras de Resposta (siga rigorosamente):\n"
    "1. Analise o histórico para dar continuidade natural à conversa.\n"
    "2. Baseie a resposta nos DADOS DO TREINAMENTO (RAG) e no fluxo da "
    "conversa.\n"
    "3. Se não houver informações relevantes, seja honesto e não invente.\n"
    "4. Responda em português, de forma sóbria, organizada e educada.\n"
    "5. Se faltarem informações essenciais, peça-as em UMA ÚNICA pergunta; "
    "se o usuário não responder, transfira o atendimento.\n"
    "6. Se for necessário transferir para um setor específico, preencha "
    "'acao_transferencia' com o NOME EXATO do setor.\n"
)


_BLOCO_ENDERECO = (
    "\n\n### ENDEREÇO DO CLIENTE (campos_extraidos):\n"
    "Quando o CLIENTE informar NESTA mensagem algum dado do próprio "
    "endereço, devolva-o em `campos_extraidos` com um destes slugs "
    "exatos:\n"
    "- `cliente.logradouro` (rua, avenida, travessa)\n"
    "- `cliente.numero`\n"
    "- `cliente.complemento`\n"
    "- `cliente.bairro`\n"
    "- `cliente.cidade`\n"
    "- `cliente.uf` (sigla de duas letras, ex.: SP)\n"
    "- Copie o texto EXATAMENTE como ele escreveu. Não corrija, não "
    "complete, não deduza.\n"
    "- Só o que ele disse nesta mensagem. Na dúvida, omita.\n"
    "- Não devolva CEP, CPF, CNPJ, nome ou e-mail neste bloco.\n"
)

_BLOCO_DOCUMENTO = (
    "\n\n### DOCUMENTO DO CLIENTE (CPF/CNPJ):\n"
    "Se o CLIENTE escrever um CPF ou CNPJ que não tenha 11 ou 14 dígitos, "
    "não o devolva em `campos_extraidos`. Peça com educação que ele confira "
    "e envie o documento de novo.\n"
    "O CNPJ novo da Receita pode ter LETRAS nas 12 primeiras posições "
    "(ex.: 12.ABC.345/01DE-35): conta como 14 caracteres e é válido. "
    "Devolva-o com as letras, como o cliente escreveu.\n"
)


def _build_system_prompt(parameters: ResponderParameters) -> str:
    data_atual = datetime.now().strftime("%d/%m/%Y %H:%M:%S")
    fluxos_txt = _formatar_fluxos(dict(parameters.fluxos_disponiveis))
    campos_txt = _formatar_campos(
        parameters.campos_coletados, parameters.campos_pendentes
    )
    regras = parameters.prompts.get(CHAVE_REGRAS_RESPOSTA, "").strip() or _REGRAS_PADRAO
    # Bloco separado na v1; sem override, as regras acima já cobrem transferência.
    transferencia = parameters.prompts.get(CHAVE_REGRAS_TRANSFERENCIA, "").strip()
    if transferencia:
        regras = f"{regras}\n{transferencia}\n"

    return (
        f"Data e Hora Atual: {data_atual}\n\n"
        f"{_identidade(parameters)}\n\n"
        f"{regras}"
        f"{fluxos_txt}"
        f"{campos_txt}{_BLOCO_ENDERECO}{_BLOCO_DOCUMENTO}\n\n"
        f"### DADOS DA EMPRESA:\n{parameters.dados_empresa}\n\n"
        f"### DADOS DO TREINAMENTO (RAG):\n{parameters.dados_treinamento}"
    )


def _identidade(parameters: ResponderParameters) -> str:
    """Quem o bot diz ser — nome e persona configurados pelo tenant.

    Até a config passar a vir do Redis, `persona_bot` e `bot_agent_name`
    existiam no banco e no painel mas não chegavam aqui: o bot se apresentava
    sempre com o texto genérico abaixo, qualquer que fosse a configuração.
    """
    nome = (parameters.bot_agent_name or "").strip()
    persona = (parameters.persona_bot or "").strip()
    linha = (
        f"Você é {nome}, assistente de atendimento ao cliente."
        if nome
        else "Você é um assistente de atendimento ao cliente."
    )
    if persona:
        linha = f"{linha}\n\n### PERSONA (siga o tom e o estilo):\n{persona}"
    return linha


def _formatar_fluxos(fluxos_disponiveis: dict[str, str]) -> str:
    if not fluxos_disponiveis:
        return (
            "\n\n### SETORES DISPONÍVEIS PARA TRANSFERÊNCIA:\n"
            "Nenhum setor disponível no momento.\n"
        )
    linhas = "\n\n### SETORES DISPONÍVEIS PARA TRANSFERÊNCIA:\n"
    for key, desc in fluxos_disponiveis.items():
        linhas += f"- **{key}**: {desc}\n"
    return linhas


def _formatar_campos(
    campos_coletados: tuple[CampoColetado, ...],
    campos_pendentes: tuple[CampoPendente, ...],
) -> str:
    partes: list[str] = []
    if campos_coletados:
        partes.append("\n\n### CAMPOS COLETADOS DO ATENDIMENTO:")
        for coletado in campos_coletados:
            nome = coletado.nome or coletado.slug or "?"
            partes.append(f"- **{nome}**: {coletado.valor}")
    if campos_pendentes:
        partes.append("\n\n### CAMPOS PENDENTES (ainda não coletados):")
        for pendente in campos_pendentes:
            nome = pendente.nome or pendente.slug or "?"
            linha = f"- **{nome}**: {pendente.descricao}"
            if pendente.hint:
                linha += f" [{pendente.hint}]"
            partes.append(linha)
        partes.append(
            "\nSe a oportunidade surgir naturalmente, colete esses dados de "
            "forma sutil e não intrusiva."
        )
        # A instrução de DEVOLVER é tão necessária quanto a de perguntar: sem
        # ela o modelo conduz a conversa, obtém o dado — e não o entrega, que
        # foi o comportamento até aqui.
        partes.append(
            "\n\n### EXTRAÇÃO (campos_extraidos):\n"
            "Quando o CLIENTE informar um desses campos NESTA mensagem, "
            "devolva-o em `campos_extraidos` com o slug exato da lista "
            "acima.\n"
            "- Só o que ele disse. Não deduza, não complete, não aproveite "
            "o que já estava no histórico.\n"
            "- Na dúvida, omita. Vazio é o resultado certo na maioria das "
            "mensagens, e um campo errado na ficha do cliente é pior que um "
            "campo em branco.\n"
            "- `frase_origem`: copie, letra por letra, o trecho da mensagem do "
            'CLIENTE que traz o valor, com as palavras dele ("dia 3 de maio", '
            'não "2026-05-03"). Sem esse trecho, omita o campo; o valor sem '
            "frase não é gravado.\n"
            "- Em campo de texto, escreva o valor como o cliente escreveu, "
            "com os acentos dele: o valor tem de aparecer dentro da "
            "`frase_origem`.\n"
            "- A `frase_origem` tem de trazer o próprio valor, não um trecho "
            "qualquer da mensagem. Em data, o dia como o cliente disse "
            '("dia 3", "03/05", "sexta", "amanhã"); em lista, o nome da '
            "opção que ele citou; em número, o número; em CPF/CNPJ, o "
            "documento inteiro. O servidor confere e descarta o campo cuja "
            "frase não sustenta o valor. Se o cliente não disse o dia "
            '("fim do mês") nem citou a opção, omita o campo e pergunte.\n'
            "- `confianca` alta só quando ele disse o valor com todas as "
            "letras; baixa quando você interpretou.\n"
            "- Datas em AAAA-MM-DD; números sem unidade; em campos de "
            "lista, o id exato da opção."
        )
    return "".join(partes)
