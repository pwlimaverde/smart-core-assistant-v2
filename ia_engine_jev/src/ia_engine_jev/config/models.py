"""`RuntimeConfig`: a config do tenant resolvida pelo servidor Rust.

Espelha o `RuntimeConfigDto` de `data_postgres/src/config_publisher.rs`, que o
Rust publica em `tenant:config:<uuid>` no Redis. Os nomes dos campos são
contrato entre os dois lados — renomear aqui sem renomear lá quebra a
deserialização em runtime, não em build.

Por que a config não vem no request: o Rust é o único que lê o Postgres e
resolve a cascata `TenantConfig > CoreSettings` (ver
`doc_dev/modelagem_dados/gerenciamento_configuracoes_ia.md`). Assim o payload
gRPC de cada mensagem de WhatsApp carrega só o `tenant_id` — chave de API e
prompt de sistema não trafegam a cada interação.
"""

from __future__ import annotations

from typing import Any

from pydantic import BaseModel, Field

from ia_engine_jev.domain.models import LlmProviderSpec

# Mapeia o nome de classe LangChain que a config carrega (herança da v1:
# `ChatGroq`, `OpenAIEmbeddings`) para o slug de provedor que
# `init_chat_model`/`init_embeddings` esperam. O lado Rust faz a mesma
# normalização em `provider_e_api_key_de`; aqui ela é refeita porque agora é o
# `ia_engine_jev` quem monta o `LlmProviderSpec`.
_SLUG_POR_FRAGMENTO: tuple[tuple[str, str], ...] = (
    ("groq", "groq"),
    ("google", "google_genai"),
    ("gemini", "google_genai"),
    ("maritaca", "maritaca"),
    ("openai", "openai"),
)

# O worker espera 60 s ou mais pela mídia inteira: principal e reserva cabem juntos.
_PRAZO_DA_MIDIA_S = 25.0


def _slug_provedor(class_name: str) -> str:
    """Converte nome de classe LangChain em slug de provedor.

    Vazio ou desconhecido devolve "", e as fábricas recusam a chamada: cair num
    provedor qualquer mandaria o texto para quem ninguém escolheu. O lado Rust
    (`slug_do_provedor`) usa a mesma tabela.
    """
    lower = (class_name or "").lower()
    for fragmento, slug in _SLUG_POR_FRAGMENTO:
        if fragmento in lower:
            return slug
    return ""


class RegraTransferencia(BaseModel):
    """Uma regra ativa do cadastro de transferência do tenant.

    Espelha a linha de `oraculo_regra_transferencia` que o Rust publica com a
    config. `gatilho_tipo`: `condicao` (um `Noul` sobre a frase) ou `intencao`
    (a intenção escolhida pelo Jev). `momento`: `imediato` ou `apos_coleta`
    (só depois de `campos_coleta` preenchidos no cartão).
    """

    id: int
    nome: str
    gatilho_tipo: str = "condicao"
    condicao: str = ""
    intencao_tag: str = ""
    exemplos_sim: list[str] = Field(default_factory=list)
    exemplos_nao: list[str] = Field(default_factory=list)
    momento: str = "imediato"
    campos_coleta: list[str] = Field(default_factory=list)
    destino_tipo: str = "padrao"
    destino_fluxo_id: int | None = None
    mensagem: str = ""
    sensibilidade: str = "media"


class RuntimeConfig(BaseModel):
    """Config consolidada de um tenant, com todos os fallbacks já aplicados."""

    tenant_id: str

    # Prompts de IA
    dados_empresa: str = ""
    persona_bot: str = ""
    bot_agent_name: str = ""

    # Mensagens automáticas
    msg_fallback: str = ""
    msg_sem_info: str = ""
    msg_transferencia: str = ""

    # LLM
    llm_class: str = ""
    model: str = ""
    llm_temperature: float = 0.0

    # Transcrição de áudio
    transcription_provider: str = ""
    transcription_model: str = ""
    transcription_enabled: bool = False

    # Visão computacional
    vision_provider: str = ""
    vision_model: str = ""

    # Embeddings e RAG
    embeddings_class: str = ""
    embeddings_model: str = ""
    chunk_size: int = 0
    chunk_overlap: int = 0

    # Thresholds
    similarity_threshold: float = 0.0
    vector_distance_threshold: float = 0.0
    # B4 — veto de confiança. `None` ou 0 = desligado (o padrão: ligar sem
    # histórico é calibrar no escuro).
    confianca_minima_transferencia: float | None = None
    # B4 — lido pelo worker para registrar a decisão; aqui só viaja junto.
    confianca_minima_automatica: float = 0.8

    # Chaves de API (decifradas pelo Rust antes de publicar)
    openai_api_key: str = ""
    groq_api_key: str = ""
    google_api_key: str = ""
    # Reserva da transcrição (CoreSetting `TRANSCRICAO_OPENAI_RESERVA_API_KEY`).
    # Vazia = sem reserva: usá-la gera cobrança, então só vale se cadastrada.
    openai_fallback_api_key: str = Field(default="", repr=False)
    # Chave da PLATAFORMA na Maritaca (CoreSetting `MARITACA_API_KEY`), sem
    # override por tenant. Vazia = o provedor recusa a chamada antes da rede.
    maritaca_api_key: str = Field(default="", repr=False)
    # Reserva do texto (CoreSettings `LLM_RESERVA_CLASS`/`LLM_RESERVA_MODEL`):
    # assume quando o provedor da empresa falha. Vazias = sem reserva.
    llm_reserva_class: str = ""
    llm_reserva_model: str = ""
    # Reserva da visão (`VISION_RESERVA_*`) e da transcrição
    # (`TRANSCRICAO_RESERVA_*`). Vazias = sem reserva.
    vision_reserva_provider: str = ""
    vision_reserva_model: str = ""
    transcricao_reserva_provider: str = ""
    transcricao_reserva_model: str = ""

    # Overrides de prompt (chave ausente => default do código, ver `prompt()`)
    prompts: dict[str, str] = Field(default_factory=dict)

    # --- Motor Jev (plano ia-engine-jev) ---------------------------------
    # Chave da PLATAFORMA (CoreSetting `TYPESAFE_API_KEY`, configuração
    # geral): uma conta para todos os tenants, sem override por tenant.
    # Fora do `repr`: um log do objeto de config não pode levar a chave.
    typesafe_api_key: str = Field(default="", repr=False)
    # Versão fixa do Jev (CoreSetting `JEV_MODELO`, tenant pode sobrepor).
    jev_modelo: str = "jev-1.13.0"
    # llm | sombra | jev — lido pelo worker, que escolhe o motor.
    motor_analise: str = "llm"
    # Tipo de entidade → descrição (`entity_types` do tenant).
    entity_descricoes: dict[str, str] = Field(default_factory=dict)
    # Pisos calibrados e estratégia por tipo de entidade (ver `decisoes/limiares`).
    jev_config: dict[str, Any] = Field(default_factory=dict)
    # Sinais automáticos da transferência: liga/desliga e sensibilidade.
    transferencia_sinais: dict[str, Any] = Field(default_factory=dict)
    transferencia_fluxo_padrao_id: int | None = None
    # Regras ativas do cadastro "Transferência para atendente".
    regras_transferencia: list[RegraTransferencia] = Field(default_factory=list)

    # ------------------------------------------------------------------ API
    def prompt(self, chave: str, padrao: str) -> str:
        """Texto do prompt `chave`, ou `padrao` quando não há override.

        O default vive no código de cada datasource de propósito: uma chave não
        semeada no banco não pode deixar a IA sem prompt, e a suíte de testes
        roda sem Redis nenhum.
        """
        valor = self.prompts.get(chave, "")
        return valor if valor.strip() else padrao

    def spec_llm(self) -> LlmProviderSpec:
        """Provedor de chat resolvido a partir de `llm_class`/`model`."""
        provider = _slug_provedor(self.llm_class)
        return LlmProviderSpec(
            provider=provider,
            model=self.model,
            api_key=self._api_key_de(provider),
            temperature=self.llm_temperature,
            reserva=self._reserva_do_llm(provider),
        )

    def _reserva_do_llm(self, principal: str) -> LlmProviderSpec | None:
        """Outro provedor, com chave e modelo; senão, sem reserva."""
        if not self.llm_reserva_class.strip() or not self.llm_reserva_model.strip():
            return None
        provider = _slug_provedor(self.llm_reserva_class)
        api_key = self._api_key_de(provider)
        if provider == principal or not api_key:
            return None
        return LlmProviderSpec(
            provider=provider,
            model=self.llm_reserva_model.strip(),
            api_key=api_key,
            temperature=self.llm_temperature,
        )

    def spec_embeddings(self) -> LlmProviderSpec:
        """Provedor de embeddings — pode diferir do LLM (ex.: Gemini para chat,
        OpenAI para embeddings), por isso resolve a chave separadamente."""
        provider = _slug_provedor(self.embeddings_class)
        return LlmProviderSpec(
            provider=provider,
            model=self.embeddings_model,
            api_key=self._api_key_de(provider),
        )

    def spec_vision(self) -> LlmProviderSpec:
        """Provedor de visão. `vision_provider` já é um slug na config (a v1
        gravava 'google'/'openai' aqui, não nome de classe), mas passa pela
        mesma normalização por segurança."""
        provider = _slug_provedor(self.vision_provider)
        return LlmProviderSpec(
            provider=provider,
            model=self.vision_model,
            api_key=self._api_key_de(provider),
            reserva=self._reserva_da_midia(
                self.vision_reserva_provider,
                self.vision_reserva_model,
                principal=(provider, self.vision_model.strip()),
            ),
            prazo_s=_PRAZO_DA_MIDIA_S,
        )

    def _reserva_da_midia(
        self, classe: str, modelo: str, *, principal: tuple[str, str]
    ) -> LlmProviderSpec | None:
        """Outro provedor ou outro modelo da mesma conta; senão, sem reserva.

        O mesmo provedor serve aqui: a cota e a indisponibilidade são por modelo,
        e a mídia não vai a mais um operador.
        """
        modelo = modelo.strip()
        if not classe.strip() or not modelo:
            return None
        provider = _slug_provedor(classe)
        api_key = self._api_key_de(provider)
        if not api_key or (provider, modelo) == principal:
            return None
        return LlmProviderSpec(
            provider=provider,
            model=modelo,
            api_key=api_key,
            prazo_s=_PRAZO_DA_MIDIA_S,
        )

    def spec_transcription(self) -> LlmProviderSpec:
        """Provedor de transcrição (tipicamente Groq/Whisper).

        A chave de reserva viaja em `extra_params`; quem decide se a usa é o
        `build_transcriber`, que a ignora quando o provedor já é a OpenAI.
        """
        provider = _slug_provedor(self.transcription_provider)
        reserva = self.openai_fallback_api_key.strip()
        return LlmProviderSpec(
            provider=provider,
            model=self.transcription_model,
            api_key=self._api_key_de(provider),
            extra_params=(
                (("openai_fallback_api_key", reserva),) if reserva else ()
            ),
            reserva=self._reserva_da_midia(
                self.transcricao_reserva_provider,
                self.transcricao_reserva_model,
                principal=(provider, self.transcription_model.strip()),
            ),
        )

    def _api_key_de(self, provider: str) -> str:
        match provider:
            case "groq":
                return self.groq_api_key
            case "google_genai":
                return self.google_api_key
            case "maritaca":
                return self.maritaca_api_key
            case "openai":
                return self.openai_api_key
            case _:
                return ""
