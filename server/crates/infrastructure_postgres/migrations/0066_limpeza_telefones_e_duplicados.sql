-- Limpeza dos telefones fora do canônico e dos contatos duplicados
-- (correção de 17/12/2026, item c), antes da trava do banco (0067/0068).
--
-- Duas funções SQL ficam no banco, espelho de `domain_whatsapp::telefone`:
-- - `telefone_chave(t)`: a forma de comparação (`telefone::chave`) — o
--   celular brasileiro sempre com o nono dígito; mesma chave = mesma pessoa;
-- - `telefone_canonico_legado(t)`: a forma canônica de um valor antigo (tira
--   `@servidor`, `:aparelho`, `.agente` e a máscara; número digitado nacional
--   ganha `55`); `NULL` quando ali não há telefone (grupo, LID, texto). O
--   código grava pela função Rust; esta só serve à limpeza.
--
-- O que faz, em todos os tenants (a migration roda com o papel dono, sem RLS):
--
-- 1. Contatos vivos com a mesma chave (`telefone_chave` da forma canônica:
--    `5588…:66`, `5588…` e `55889…` são a mesma pessoa) são unidos. O
--    principal é o mais antigo (`data_cadastro`, depois `id`). Do duplicado
--    vão para o principal: atendimentos (e com eles as mensagens, que ficam no
--    atendimento — nenhuma mensagem é apagada), vínculos com cliente, JIDs da
--    conexão (`whatsapp_contact`), entradas da lista branca e o histórico de
--    nome. Campo vazio do principal é completado com o do duplicado (nome,
--    e-mail, perfil, foto, cargo, segmento, observações); `ativo` fica ligado
--    se um dos dois estava; `ia_ativa` é a do principal.
--    O duplicado não é apagado: fica excluído (`excluido_em`), inativo, com
--    `metadados.unido_a` = id do principal e `metadados.telefone_original`.
-- 2. Todo telefone de contato fora do canônico (vivo ou excluído) passa à
--    forma canônica, com o valor antigo em `metadados.telefone_original`.
-- 3. Lista branca: o número passa à forma canônica; entradas vivas com a
--    mesma chave são unidas na mais antiga (fica ativa se uma delas estava;
--    o contato ligado é preservado); as demais ficam excluídas e inativas.
--
-- Cada linha alterada tem a foto de antes (`to_jsonb`) em
-- `telefone_limpeza_log`, para auditoria e reversão. Valor que não é telefone
-- (grupo, LID com `@lid`, texto) não é tocado: a 0068 só valida a restrição
-- quando não sobra nenhum.
--
-- Funções: `DROP FUNCTION telefone_canonico_legado(text), telefone_chave(text);`
-- depois da reversão.
--
-- REVERSÃO (nesta ordem; o backup `pg_dump` de antes do deploy também serve).
-- A restrição da 0067 sai antes, porque valores antigos voltam:
--   ALTER TABLE oraculo_contato    DROP CONSTRAINT IF EXISTS oraculo_contato_telefone_canonico;
--   ALTER TABLE whatsapp_whitelist DROP CONSTRAINT IF EXISTS whatsapp_whitelist_telefone_canonico;
--   -- a) lista branca: a foto mais antiga de cada entrada, depois o contato
--   --    que tinha antes da união dos contatos
--   UPDATE whatsapp_whitelist w
--      SET phone_number = r.phone_number, contact_id = r.contact_id, active = r.active,
--          excluido_em = r.excluido_em, excluido_por_id = r.excluido_por_id
--     FROM (SELECT DISTINCT ON (linha_id) linha_id, antes FROM telefone_limpeza_log
--            WHERE tabela = 'whatsapp_whitelist' AND antes IS NOT NULL
--            ORDER BY linha_id, id) l,
--          jsonb_populate_record(NULL::whatsapp_whitelist, l.antes) r
--    WHERE w.id = l.linha_id;
--   UPDATE whatsapp_whitelist x SET contact_id = (l.dados->>'de')::int
--     FROM telefone_limpeza_log l
--    WHERE l.tabela = 'whatsapp_whitelist' AND l.acao = 'movido' AND x.id = l.linha_id;
--   -- b) contatos: a foto mais antiga de cada linha (tirada antes de mudar)
--   UPDATE oraculo_contato c
--      SET telefone = r.telefone, nome_contato = r.nome_contato, email = r.email,
--          nome_perfil_whatsapp = r.nome_perfil_whatsapp, ativo = r.ativo,
--          metadados = r.metadados, foto_perfil = r.foto_perfil,
--          foto_perfil_url_origem = r.foto_perfil_url_origem,
--          foto_verificada_em = r.foto_verificada_em, excluido_em = r.excluido_em,
--          cargo = r.cargo, segmento = r.segmento, observacoes = r.observacoes,
--          ultima_interacao = r.ultima_interacao
--     FROM (SELECT DISTINCT ON (linha_id) linha_id, antes FROM telefone_limpeza_log
--            WHERE tabela = 'oraculo_contato' ORDER BY linha_id, id) l,
--          jsonb_populate_record(NULL::oraculo_contato, l.antes) r
--    WHERE c.id = l.linha_id;
--   -- c) vínculos movidos voltam ao duplicado; o vínculo removido é recriado
--   UPDATE oraculo_atendimento x SET contato_id = (l.dados->>'de')::int
--     FROM telefone_limpeza_log l WHERE l.tabela = 'oraculo_atendimento' AND x.id = l.linha_id;
--   UPDATE whatsapp_contact x SET contact_id = (l.dados->>'de')::int
--     FROM telefone_limpeza_log l WHERE l.tabela = 'whatsapp_contact' AND x.id = l.linha_id;
--   UPDATE contato_nome_historico x SET contato_id = (l.dados->>'de')::int
--     FROM telefone_limpeza_log l WHERE l.tabela = 'contato_nome_historico' AND x.id = l.linha_id;
--   UPDATE oraculo_cliente_contatos x SET contato_id = (l.dados->>'de')::int
--     FROM telefone_limpeza_log l
--    WHERE l.tabela = 'oraculo_cliente_contatos' AND l.acao = 'movido' AND x.id = l.linha_id;
--   INSERT INTO oraculo_cliente_contatos
--   SELECT (jsonb_populate_record(NULL::oraculo_cliente_contatos, l.antes)).*
--     FROM telefone_limpeza_log l
--    WHERE l.tabela = 'oraculo_cliente_contatos' AND l.acao = 'removido';

CREATE OR REPLACE FUNCTION telefone_chave(t text)
RETURNS text
LANGUAGE sql
IMMUTABLE
PARALLEL SAFE
AS $$
    SELECT CASE
        -- 55 + DDD + celular de 8 dígitos (12): a forma com o nono dígito.
        WHEN t ~ '^55[1-9]{2}[6-9][0-9]{7}$' THEN substr(t, 1, 4) || '9' || substr(t, 5)
        ELSE t
    END
$$;

CREATE OR REPLACE FUNCTION telefone_canonico_legado(t text)
RETURNS text
LANGUAGE sql
IMMUTABLE
PARALLEL SAFE
AS $$
    SELECT CASE
        WHEN t IS NULL OR btrim(t) = '' THEN NULL
        WHEN btrim(t) ~ '^[0-9]{8,15}$' THEN btrim(t)
        -- Grupo, LID, transmissão e canal não são telefone.
        WHEN lower(btrim(t)) ~ '@(g\.us|lid|broadcast|newsletter)$' THEN NULL
        -- JID ou número com sufixo: `usuario[.agente][:aparelho][@servidor]`.
        WHEN btrim(t) ~ '[@:]' THEN
            CASE
                WHEN split_part(split_part(split_part(btrim(t), '@', 1), ':', 1), '.', 1)
                     ~ '^[0-9]{8,15}$'
                THEN split_part(split_part(split_part(btrim(t), '@', 1), ':', 1), '.', 1)
            END
        -- Digitado com máscara: letra recusa; 10–11 dígitos ganham o `55`.
        WHEN btrim(t) ~ '[A-Za-z]' THEN NULL
        WHEN length(regexp_replace(t, '[^0-9]', '', 'g')) IN (10, 11)
            THEN '55' || regexp_replace(t, '[^0-9]', '', 'g')
        WHEN length(regexp_replace(t, '[^0-9]', '', 'g')) BETWEEN 12 AND 15
            THEN regexp_replace(t, '[^0-9]', '', 'g')
    END
$$;

CREATE TABLE telefone_limpeza_log (
    id         SERIAL PRIMARY KEY,
    tenant_id  UUID NOT NULL REFERENCES tenants_tenant(id) ON DELETE CASCADE,
    -- oraculo_contato | whatsapp_whitelist | oraculo_atendimento |
    -- oraculo_cliente_contatos | whatsapp_contact | contato_nome_historico
    tabela     VARCHAR(40) NOT NULL,
    linha_id   INT NOT NULL,
    -- normalizado | principal | unido | movido | removido
    acao       VARCHAR(20) NOT NULL,
    antes      JSONB NULL,
    dados      JSONB NOT NULL DEFAULT '{}',
    criado_em  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE telefone_limpeza_log ENABLE ROW LEVEL SECURITY;
ALTER TABLE telefone_limpeza_log FORCE  ROW LEVEL SECURITY;
CREATE POLICY telefone_limpeza_log_tenant_isolation ON telefone_limpeza_log
    FOR ALL USING (tenant_id = NULLIF(current_setting('app.current_tenant', true), '')::uuid);
CREATE INDEX telefone_limpeza_log_tabela_linha ON telefone_limpeza_log (tabela, linha_id);

-- 1. Mapa duplicado → principal (contatos vivos com a mesma chave).
CREATE TEMP TABLE _contato_canonico ON COMMIT DROP AS
SELECT id, tenant_id, data_cadastro,
       telefone_canonico_legado(telefone) AS canonico,
       telefone_chave(telefone_canonico_legado(telefone)) AS chave
  FROM oraculo_contato
 WHERE excluido_em IS NULL;

CREATE TEMP TABLE _uniao ON COMMIT DROP AS
SELECT id AS duplicado, tenant_id,
       first_value(id) OVER (PARTITION BY tenant_id, chave
                             ORDER BY data_cadastro, id) AS principal
  FROM _contato_canonico
 WHERE chave IS NOT NULL;
DELETE FROM _uniao WHERE duplicado = principal;

-- Fotos de antes: principais e duplicados.
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, antes, dados)
SELECT c.tenant_id, 'oraculo_contato', c.id, 'principal', to_jsonb(c),
       jsonb_build_object('duplicados', (SELECT jsonb_agg(u.duplicado ORDER BY u.duplicado)
                                           FROM _uniao u WHERE u.principal = c.id))
  FROM oraculo_contato c
 WHERE c.id IN (SELECT principal FROM _uniao);
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, antes, dados)
SELECT c.tenant_id, 'oraculo_contato', c.id, 'unido', to_jsonb(c),
       jsonb_build_object('para', u.principal)
  FROM oraculo_contato c JOIN _uniao u ON u.duplicado = c.id;

-- Vínculos que mudam de contato (registrados antes de mover).
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, dados)
SELECT a.tenant_id, 'oraculo_atendimento', a.id, 'movido',
       jsonb_build_object('de', u.duplicado, 'para', u.principal)
  FROM oraculo_atendimento a JOIN _uniao u ON u.duplicado = a.contato_id;
UPDATE oraculo_atendimento a SET contato_id = u.principal
  FROM _uniao u WHERE a.contato_id = u.duplicado;

INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, dados)
SELECT w.tenant_id, 'whatsapp_contact', w.id, 'movido',
       jsonb_build_object('de', u.duplicado, 'para', u.principal)
  FROM whatsapp_contact w JOIN _uniao u ON u.duplicado = w.contact_id;
UPDATE whatsapp_contact w SET contact_id = u.principal
  FROM _uniao u WHERE w.contact_id = u.duplicado;

INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, dados)
SELECT h.tenant_id, 'contato_nome_historico', h.id, 'movido',
       jsonb_build_object('de', u.duplicado, 'para', u.principal)
  FROM contato_nome_historico h JOIN _uniao u ON u.duplicado = h.contato_id;
UPDATE contato_nome_historico h SET contato_id = u.principal
  FROM _uniao u WHERE h.contato_id = u.duplicado;

-- Lista branca ligada ao duplicado passa ao principal (a união das entradas
-- repetidas é o passo 3).
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, dados)
SELECT w.tenant_id, 'whatsapp_whitelist', w.id, 'movido',
       jsonb_build_object('de', u.duplicado, 'para', u.principal)
  FROM whatsapp_whitelist w JOIN _uniao u ON u.duplicado = w.contact_id;
UPDATE whatsapp_whitelist w SET contact_id = u.principal
  FROM _uniao u WHERE w.contact_id = u.duplicado;

-- Vínculo com cliente: o que o principal já tem fica; o repetido sai (a foto
-- de antes permite recriá-lo); o resto passa ao principal.
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, antes, dados)
SELECT u.tenant_id, 'oraculo_cliente_contatos', v.id, 'removido', to_jsonb(v),
       jsonb_build_object('de', u.duplicado, 'para', u.principal)
  FROM oraculo_cliente_contatos v JOIN _uniao u ON u.duplicado = v.contato_id
 WHERE EXISTS (SELECT 1 FROM oraculo_cliente_contatos p
                WHERE p.contato_id = u.principal AND p.cliente_id = v.cliente_id);
DELETE FROM oraculo_cliente_contatos v
 USING _uniao u
 WHERE v.contato_id = u.duplicado
   AND EXISTS (SELECT 1 FROM oraculo_cliente_contatos p
                WHERE p.contato_id = u.principal AND p.cliente_id = v.cliente_id);
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, dados)
SELECT u.tenant_id, 'oraculo_cliente_contatos', v.id, 'movido',
       jsonb_build_object('de', u.duplicado, 'para', u.principal)
  FROM oraculo_cliente_contatos v JOIN _uniao u ON u.duplicado = v.contato_id;
UPDATE oraculo_cliente_contatos v SET contato_id = u.principal
  FROM _uniao u WHERE v.contato_id = u.duplicado;

-- O principal completa o que não tinha com o que os duplicados tinham (o
-- duplicado mais antigo primeiro).
UPDATE oraculo_contato p
   SET nome_contato         = COALESCE(NULLIF(p.nome_contato, ''), d.nome_contato),
       email                = COALESCE(NULLIF(p.email, ''), d.email),
       nome_perfil_whatsapp = COALESCE(NULLIF(p.nome_perfil_whatsapp, ''), d.nome_perfil_whatsapp),
       foto_perfil          = COALESCE(NULLIF(p.foto_perfil, ''), d.foto_perfil),
       foto_perfil_url_origem = CASE WHEN COALESCE(p.foto_perfil, '') = ''
                                     THEN d.foto_perfil_url_origem
                                     ELSE p.foto_perfil_url_origem END,
       foto_verificada_em   = CASE WHEN COALESCE(p.foto_perfil, '') = ''
                                   THEN COALESCE(d.foto_verificada_em, p.foto_verificada_em)
                                   ELSE p.foto_verificada_em END,
       cargo                = COALESCE(NULLIF(p.cargo, ''), d.cargo),
       segmento             = COALESCE(NULLIF(p.segmento, ''), d.segmento),
       observacoes          = COALESCE(NULLIF(p.observacoes, ''), d.observacoes),
       ultima_interacao     = GREATEST(p.ultima_interacao, d.ultima_interacao),
       ativo                = p.ativo OR d.ativo,
       metadados            = COALESCE(p.metadados, '{}'::jsonb)
                              || jsonb_build_object('unificado_de', d.ids)
  FROM (
        SELECT u.principal,
               (array_agg(c.nome_contato ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.nome_contato, '') <> ''))[1] AS nome_contato,
               (array_agg(c.email ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.email, '') <> ''))[1] AS email,
               (array_agg(c.nome_perfil_whatsapp ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.nome_perfil_whatsapp, '') <> ''))[1] AS nome_perfil_whatsapp,
               (array_agg(c.foto_perfil ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.foto_perfil, '') <> ''))[1] AS foto_perfil,
               (array_agg(c.foto_perfil_url_origem ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.foto_perfil, '') <> ''))[1] AS foto_perfil_url_origem,
               (array_agg(c.foto_verificada_em ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.foto_perfil, '') <> ''))[1] AS foto_verificada_em,
               (array_agg(c.cargo ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.cargo, '') <> ''))[1] AS cargo,
               (array_agg(c.segmento ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.segmento, '') <> ''))[1] AS segmento,
               (array_agg(c.observacoes ORDER BY c.data_cadastro, c.id)
                   FILTER (WHERE COALESCE(c.observacoes, '') <> ''))[1] AS observacoes,
               MAX(c.ultima_interacao) AS ultima_interacao,
               bool_or(c.ativo) AS ativo,
               jsonb_agg(c.id ORDER BY c.id) AS ids
          FROM _uniao u JOIN oraculo_contato c ON c.id = u.duplicado
         GROUP BY u.principal
       ) d
 WHERE p.id = d.principal;

-- O duplicado fica excluído, inativo e com o telefone canônico (o índice
-- único só vale para os vivos), apontando para o principal.
UPDATE oraculo_contato c
   SET excluido_em = NOW(),
       ativo       = FALSE,
       metadados   = COALESCE(c.metadados, '{}'::jsonb)
                     || jsonb_build_object('unido_a', u.principal,
                                           'telefone_original', c.telefone),
       telefone    = COALESCE(telefone_canonico_legado(c.telefone), c.telefone)
  FROM _uniao u
 WHERE c.id = u.duplicado;

-- 2. Os demais telefones fora do canônico (vivos e excluídos).
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, antes)
SELECT c.tenant_id, 'oraculo_contato', c.id, 'normalizado', to_jsonb(c)
  FROM oraculo_contato c
 WHERE c.telefone !~ '^[0-9]{8,15}$'
   AND telefone_canonico_legado(c.telefone) IS NOT NULL
   AND NOT EXISTS (SELECT 1 FROM _uniao u WHERE u.duplicado = c.id);
UPDATE oraculo_contato c
   SET metadados = COALESCE(c.metadados, '{}'::jsonb)
                   || jsonb_build_object('telefone_original', c.telefone),
       telefone  = telefone_canonico_legado(c.telefone)
 WHERE c.telefone !~ '^[0-9]{8,15}$'
   AND telefone_canonico_legado(c.telefone) IS NOT NULL;

-- 3. Lista branca: entradas vivas com a mesma chave viram uma só.
CREATE TEMP TABLE _entrada ON COMMIT DROP AS
SELECT id, tenant_id,
       first_value(id) OVER (PARTITION BY tenant_id,
                                          telefone_chave(telefone_canonico_legado(phone_number))
                             ORDER BY created_at, id) AS principal
  FROM whatsapp_whitelist
 WHERE excluido_em IS NULL
   AND telefone_canonico_legado(phone_number) IS NOT NULL;
DELETE FROM _entrada WHERE id = principal;

INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, antes, dados)
SELECT w.tenant_id, 'whatsapp_whitelist', w.id, 'unido', to_jsonb(w),
       jsonb_build_object('para', e.principal)
  FROM whatsapp_whitelist w JOIN _entrada e ON e.id = w.id;
INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, antes)
SELECT w.tenant_id, 'whatsapp_whitelist', w.id, 'principal', to_jsonb(w)
  FROM whatsapp_whitelist w
 WHERE w.id IN (SELECT principal FROM _entrada);

UPDATE whatsapp_whitelist p
   SET active     = p.active OR d.algum_ativo,
       contact_id = COALESCE(p.contact_id, d.contato)
  FROM (SELECT e.principal, bool_or(w.active) AS algum_ativo,
               (array_agg(w.contact_id ORDER BY w.created_at, w.id)
                   FILTER (WHERE w.contact_id IS NOT NULL))[1] AS contato
          FROM _entrada e JOIN whatsapp_whitelist w ON w.id = e.id
         GROUP BY e.principal) d
 WHERE p.id = d.principal;

UPDATE whatsapp_whitelist w
   SET excluido_em  = NOW(),
       active       = FALSE,
       phone_number = telefone_canonico_legado(w.phone_number)
  FROM _entrada e
 WHERE w.id = e.id;

INSERT INTO telefone_limpeza_log (tenant_id, tabela, linha_id, acao, antes)
SELECT w.tenant_id, 'whatsapp_whitelist', w.id, 'normalizado', to_jsonb(w)
  FROM whatsapp_whitelist w
 WHERE w.phone_number !~ '^[0-9]{8,15}$'
   AND telefone_canonico_legado(w.phone_number) IS NOT NULL;
UPDATE whatsapp_whitelist w
   SET phone_number = telefone_canonico_legado(w.phone_number)
 WHERE w.phone_number !~ '^[0-9]{8,15}$'
   AND telefone_canonico_legado(w.phone_number) IS NOT NULL;
