-- Confere os dados fictícios depois das migrações da `dev`. Qualquer diferença
-- derruba o passo. Todas as conferências rodam antes de falhar.
CREATE TABLE conferencia.falha (motivo TEXT NOT NULL);

-- Nenhuma tabela da `main` some nem perde linha. As exceções são declaradas aqui,
-- com a quantidade exata: uma migração que apague dado precisa passar por esta lista.
CREATE TABLE conferencia.perda_esperada (tabela TEXT PRIMARY KEY, linhas BIGINT NOT NULL);
-- 0066: o vínculo repetido das duas Anas com a mesma empresa.
INSERT INTO conferencia.perda_esperada
SELECT 'oraculo_cliente_contatos', 1 FROM conferencia.caso WHERE com_sujeira;
-- 0078: `chat_gpt_4o`, que ninguém lia.
INSERT INTO conferencia.perda_esperada
SELECT 'feature_flags', COUNT(*) FROM conferencia.linha
 WHERE tabela = 'feature_flags' AND chave = 'chat_gpt_4o'
   AND EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version = 78);

DO $$
DECLARE r RECORD; depois BIGINT; perda BIGINT;
BEGIN
    FOR r IN SELECT * FROM conferencia.antes ORDER BY tabela LOOP
        IF to_regclass(format('public.%I', r.tabela)) IS NULL THEN
            INSERT INTO conferencia.falha VALUES (format('a tabela %s sumiu', r.tabela));
            CONTINUE;
        END IF;
        IF r.chave IS NULL THEN
            EXECUTE format('SELECT COUNT(*) FROM public.%I', r.tabela) INTO depois;
        ELSE
            -- As mesmas linhas: linha nova não esconde linha apagada.
            EXECUTE format('SELECT COUNT(*) FROM public.%I x JOIN conferencia.linha l
                              ON l.tabela = %L AND l.chave = x.%I::text',
                           r.tabela, r.tabela, r.chave) INTO depois;
        END IF;
        SELECT COALESCE(MAX(linhas), 0) INTO perda
          FROM conferencia.perda_esperada WHERE tabela = r.tabela;
        IF depois < r.linhas - perda THEN
            INSERT INTO conferencia.falha
            VALUES (format('%s: %s linhas antes, %s delas depois (perda esperada: %s)',
                           r.tabela, r.linhas, depois, perda));
        END IF;
    END LOOP;
END $$;

-- Contagem exata do que a operação usa todo dia: nem perda, nem linha inventada.
INSERT INTO conferencia.falha
SELECT format('%s: esperava %s linhas, há %s', x.tabela, a.linhas - COALESCE(p.linhas, 0), x.n)
  FROM (SELECT 'oraculo_contato' AS tabela, COUNT(*) AS n FROM oraculo_contato
        UNION ALL SELECT 'oraculo_atendimento', COUNT(*) FROM oraculo_atendimento
        UNION ALL SELECT 'oraculo_mensagem', COUNT(*) FROM oraculo_mensagem
        UNION ALL SELECT 'oraculo_cliente', COUNT(*) FROM oraculo_cliente
        UNION ALL SELECT 'oraculo_cliente_contatos', COUNT(*) FROM oraculo_cliente_contatos
        UNION ALL SELECT 'whatsapp_contact', COUNT(*) FROM whatsapp_contact
        UNION ALL SELECT 'whatsapp_whitelist', COUNT(*) FROM whatsapp_whitelist) x
  JOIN conferencia.antes a USING (tabela)
  LEFT JOIN conferencia.perda_esperada p USING (tabela)
 WHERE x.n <> a.linhas - COALESCE(p.linhas, 0);

INSERT INTO conferencia.falha
SELECT format('%s: %s linha(s) com o conteúdo trocado', a.tipo, COUNT(*))
  FROM conferencia.conteudo a
  LEFT JOIN (SELECT 'mensagem' AS tipo, id, conteudo AS valor FROM oraculo_mensagem
             UNION ALL SELECT 'nome do contato', id, nome_contato FROM oraculo_contato
             UNION ALL SELECT 'e-mail do contato', id, email FROM oraculo_contato
             UNION ALL SELECT 'nome do cliente', id, nome_fantasia FROM oraculo_cliente
             UNION ALL SELECT 'situação da conversa', id, status FROM oraculo_atendimento) d
    USING (tipo, id)
 WHERE a.valor IS DISTINCT FROM d.valor
 GROUP BY a.tipo;

INSERT INTO conferencia.falha
SELECT m.motivo FROM (VALUES
    ('contato vivo sem telefone no formato aceito',
     EXISTS (SELECT 1 FROM oraculo_contato
              WHERE excluido_em IS NULL AND telefone !~ '^[0-9]{8,15}$')),
    ('contato vivo sem o número na tabela de números',
     EXISTS (SELECT 1 FROM oraculo_contato c
              WHERE c.excluido_em IS NULL
                AND NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone t
                                 WHERE t.contato_id = c.id AND t.telefone = c.telefone
                                   AND t.principal AND t.excluido_em IS NULL))),
    ('quantidade de contatos vivos errada',
     (SELECT COUNT(*) FROM oraculo_contato WHERE excluido_em IS NULL)
       <> (SELECT COUNT(*) FROM conferencia.contato WHERE nome <> 'Ana dupla')),
    ('a conversa da Ana dupla não passou para a Ana',
     (SELECT COUNT(*) FROM oraculo_atendimento a JOIN oraculo_contato c ON c.id = a.contato_id
       WHERE c.nome_contato = 'Ana')
       <> (SELECT COUNT(*) FROM conferencia.contato WHERE nome LIKE 'Ana%')),
    ('o LID virou telefone reconhecido',
     NOT EXISTS (SELECT 1 FROM oraculo_contato_telefone t JOIN oraculo_contato c ON c.id = t.contato_id
                  WHERE c.nome_contato = 'Dora' AND t.tipo <> 'telefone')),
    ('conversa sem o número em que aconteceu',
     EXISTS (SELECT 1 FROM oraculo_atendimento WHERE telefone_conversa IS NULL)),
    ('remetente com sufixo de aparelho',
     EXISTS (SELECT 1 FROM oraculo_mensagem WHERE remetente ~ ':')),
    ('mensagem fora de uma conversa do mesmo tenant',
     EXISTS (SELECT 1 FROM oraculo_mensagem m LEFT JOIN oraculo_atendimento a
                 ON a.id = m.atendimento_id AND a.tenant_id = m.tenant_id
              WHERE a.id IS NULL)),
    ('e-mail do contato não foi para a tabela de e-mails',
     (SELECT COUNT(*) FROM oraculo_contato_email WHERE principal)
       <> (SELECT COUNT(*) FROM conferencia.contato WHERE COALESCE(email, '') <> '')),
    ('contato com empresa sem exatamente uma principal',
     EXISTS (SELECT 1 FROM oraculo_cliente_contatos
              GROUP BY contato_id HAVING COUNT(*) FILTER (WHERE principal) <> 1)),
    ('lista de ignorados não ligou o celular na outra forma',
     (SELECT com_sujeira FROM conferencia.caso)
       AND EXISTS (SELECT 1 FROM whatsapp_whitelist WHERE contact_id IS NULL)),
    ('empresa existente sem a IA ligada para contato novo',
     (SELECT com_sujeira FROM conferencia.caso)
       AND (SELECT COUNT(*) FROM tenants_tenantconfig WHERE ia_contato_novo)
           <> (SELECT COUNT(*) FROM tenants_tenant)),
    ('tabela com tenant_id sem RLS forçado',
     EXISTS (SELECT 1 FROM pg_class k JOIN pg_attribute a ON a.attrelid = k.oid
              WHERE k.relnamespace = 'public'::regnamespace AND k.relkind = 'r'
                AND a.attname = 'tenant_id' AND NOT a.attisdropped
                AND k.relname NOT IN (SELECT tabela FROM conferencia.antes)
                AND NOT (k.relrowsecurity AND k.relforcerowsecurity)))
) m(motivo, ruim)
 WHERE m.ruim IS NOT FALSE;

SELECT a.tabela, a.linhas AS antes,
       (xpath('/row/n/text()', query_to_xml(format('SELECT COUNT(*) AS n FROM public.%I', a.tabela),
                                            FALSE, TRUE, '')))[1]::text::bigint AS depois
  FROM conferencia.antes a
 WHERE a.linhas > 0 AND to_regclass(format('public.%I', a.tabela)) IS NOT NULL
 ORDER BY a.tabela;
SELECT motivo AS falhas FROM conferencia.falha;
DO $$ BEGIN
    IF EXISTS (SELECT 1 FROM conferencia.falha) THEN
        RAISE EXCEPTION 'a passagem da main para a dev não preservou os dados (ver a lista acima)';
    END IF;
END $$;
