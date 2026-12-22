# Documentação auxiliar — Sugestão de escrita

> Coletado em 2026-12-22. Plano: `plano_completo_sugestao-de-escrita.md`.

## Referências de produto
- Zendesk, corretor sem IA: sublinhado, correções por clique, chave da conta e controle do agente. https://support.zendesk.com/hc/en-us/articles/10236506512538-Checking-spelling-and-grammar-in-ticket-conversations
- Zendesk, Smart Composer (IA a pedido do agente). https://support.zendesk.com/hc/en-us/articles/9731499989786-Smart-Composer
- Intercom: reescrever e corrigir gramática na caixa de resposta, com revisão humana. https://www.intercom.com/help/en/articles/6955446-fin-ai-copilot-for-help-desk
- Helpshift, AI Compose. https://support.helpshift.com/hc/faq/1266-agent-copilot-ai-compose
- Tiptap: 800 ms de espera por padrão (`debounceTimeout`), `reloadOnUpdate`, modo manual. https://tiptap.dev/docs/content-ai/capabilities/suggestion/features/configure-when-to-load-suggestions
- Grammarly, atraso ao digitar. https://www.grammarly.com/blog/engineering/reducing-text-input-lag/

As páginas de Intercom, Helpshift, Smart Composer e Grammarly foram vistas só pelo resumo da busca.

## Gemini (páginas oficiais)
- Preço por milhão de tokens, cota paga (entrada / saída): 2.5-flash-lite US$ 0,10 / 0,40; 3.1-flash-lite 0,25 / 1,50; 3.5-flash-lite 0,30 / 2,50. https://aistudio.google.com/docs/pricing
- Termos (vigência 2026-03-23): cota gratuita usa o conteúdo para melhorar produtos, com revisão humana possível, e pede para não enviar dado pessoal; cota paga não usa para isso e registra por tempo limitado contra abuso. https://aistudio.google.com/docs/terms
- Desativação: 2.5-flash-lite sem data anunciada; 3.1-flash-lite em 2027-05-07. https://aistudio.google.com/docs/deprecations
- Relato de 404 em modelos 2.5 (fórum, não oficial). https://discuss.ai.google.dev/t/gemini-2-5-flash-and-gemini-2-5-flash-lite-returning-404-no-longer-available-today-july-9-contradicts-oct-16-2026-shutdown-date/174267

## LangChain (Context7: `/langchain-ai/docs`, `/langchain-ai/langchain-google`)
- `init_chat_model(..., temperature, timeout, max_tokens, max_retries)`; `max_retries` padrão 6.
- Google: `max_tokens` é apelido de `max_output_tokens`. Para não repetir, `max_retries=1`; `0` volta ao padrão de 5.
- Raciocínio: `thinking_budget=0` no 2.5; `thinking_level` no 3 ou superior.
- `with_structured_output(Schema, include_raw=True)` devolve `raw`, `parsed` e `parsing_error`; os tokens estão em `raw.usage_metadata`.

## Flutter (Context7: `/websites/api_flutter_dev`)
- `SpellCheckConfiguration(spellCheckService, misspelledTextStyle, spellCheckSuggestionsToolbarBuilder)`.
- `SpellCheckService.fetchSpellCheckSuggestions(Locale, String)` devolve `Future<List<SuggestionSpan>?>`; `null` = pedido cancelado.
- `DefaultSpellCheckService`: só Android e iOS. https://api.flutter.dev/flutter/services/DefaultSpellCheckService-class.html

### Pacotes avaliados e descartados
- `universal_spell_check` 0.1.3: autor não verificado, 1 curtida; declara ter sido executado só em macOS e web. https://pub.dev/packages/universal_spell_check
- `native_spell_checker` 0.4.4: autor não verificado, 2 curtidas; avisa que o clique direito não move o cursor em desktop. https://pub.dev/packages/native_spell_checker

## LGPD
- Resolução CD/ANPD 19/2024, transferência internacional. https://www.gov.br/anpd/pt-br/assuntos/assuntos-internacionais/transferencia-internacional-de-dados/international-affairs
- Fim do prazo das cláusulas-padrão em 23/08/2025. https://www.mayerbrown.com/pt/insights/publications/2025/08/end-of-grace-period-implementation-of-brazils-standard-contractual-clauses-in-international-transfers-of-personal-data

Lidas pelo resumo da busca; não substituem parecer jurídico.
