-- Remetente da mensagem sem o sufixo de aparelho (`5511…:66`).
--
-- Antes da F0 (telefone canônico, 12/12/2026) a ingestão gravava em
-- `oraculo_mensagem.remetente` o JID do participante com o número do aparelho.
-- Desde a F0 o domínio corta o sufixo (`domain_whatsapp::telefone::do_jid`);
-- esta migration corrige as linhas antigas, para o remetente ser o mesmo
-- telefone das demais mensagens do contato.
--
-- Aditiva e reversível: o valor original fica em `metadados.remetente_original`.
-- Para desfazer:
--   UPDATE oraculo_mensagem
--      SET remetente = metadados->>'remetente_original',
--          metadados = metadados - 'remetente_original'
--    WHERE metadados ? 'remetente_original';
--
-- Só toca o formato exato "dígitos:dígitos" — `atendente`, `bot` e o
-- telefone canônico não casam com o padrão. Os contatos (`oraculo_contato`)
-- não são reescritos aqui: juntar duplicados é outro plano.
UPDATE oraculo_mensagem
   SET metadados = COALESCE(metadados, '{}'::jsonb)
                   || jsonb_build_object('remetente_original', remetente),
       remetente = split_part(remetente, ':', 1)
 WHERE remetente ~ '^[0-9]+:[0-9]+$';
