import 'dart:convert';

import 'package:api_client/api_client.dart' as proto;
import 'package:fixnum/fixnum.dart';
import 'package:http/http.dart' as http;

import '../../domain/gateways/atendimento_gateway.dart';
import '../../domain/model/atendimento_iniciado.dart';
import '../../domain/model/atendimento_evento.dart';
import '../../domain/model/atendimento_resumo.dart';
import '../../domain/model/mensagem_thread.dart';
import '../../domain/model/ficha.dart';
import 'analise_do_proto.dart';
import '../../domain/model/midia_mensagem.dart';
import '../../domain/model/quadro.dart';
import '../../domain/model/evento_timeline.dart';
import '../../domain/model/contato_da_conversa.dart';
import '../../domain/model/encaminhamento.dart';
import '../../domain/model/sugestao_escrita.dart';

/// Adapter Web do [AtendimentoGateway] via gRPC-Web (`AdminServiceClient`).
///
/// Único ponto do módulo que fala com o transporte: nenhuma outra camada
/// (repositórios/usecases/controllers/telas) referencia `proto.*` (DIP). O
/// desktop usa `LocalEngineGateway` no lugar deste, sem mudar nada acima.
///
/// **Sem try/catch:** a exceção do transporte sobe crua para o `mapError` do
/// repositório. Antes, cada método traduzia por conta própria, e o `catch`
/// genérico interpolava a exceção na mensagem do erro — que terminava exibida na
/// tela.
final class AtendimentoRemoteGateway implements AtendimentoGateway {
  final proto.AdminServiceClient _client;

  /// Cliente HTTP do PUT no bucket. Injetável para o teste poder observar o
  /// header `Content-Type` — que é onde o upload quebra na prática, e é uma
  /// falha silenciosa (o R2 responde 403 sem dizer por quê).
  final http.Client _http;

  AtendimentoRemoteGateway({
    required proto.AdminServiceClient client,
    http.Client? httpClient,
  }) : _client = client, // ignore: prefer_initializing_formals
       _http = httpClient ?? http.Client();

  @override
  Future<List<AtendimentoResumo>> listAtendimentos({
    String status = 'fila',
    int? departamentoId,
    int limit = 50,
    String busca = '',
    bool somenteMeus = false,
    bool somenteNaoLidos = false,
  }) async {
    final resp = await _client.listAtendimentos(
      proto.ListAtendimentosRequest(
        status: status,
        departamentoId: departamentoId ?? 0,
        limit: limit,
        busca: busca,
        somenteMeus: somenteMeus,
        somenteNaoLidos: somenteNaoLidos,
      ),
    );
    return resp.atendimentos.map(_paraAtendimentoResumo).toList();
  }

  @override
  Future<List<MensagemThread>> getThread({
    required int atendimentoId,
    int limit = 50,
    int offset = 0,
    int? beforeId,
  }) async {
    final resp = await _client.getThread(
      proto.GetThreadRequest(
        atendimentoId: atendimentoId,
        limit: limit,
        offset: offset,
        beforeId: beforeId,
      ),
    );
    return resp.mensagens.map(_paraMensagemThread).toList();
  }

  @override
  Future<AtendimentoIniciado> iniciarAtendimento({
    required int contatoId,
    required int fluxoId,
    required int etapaInicialId,
    int? departamentoId,
    String? assunto,
    int? numeroId,
  }) async {
    final r = await _client.iniciarAtendimentoManual(
      proto.IniciarAtendimentoManualRequest(
        contatoId: contatoId,
        fluxoId: fluxoId,
        etapaInicialId: etapaInicialId,
        departamentoId: departamentoId,
        assunto: assunto,
        telefoneId: numeroId,
      ),
    );
    return AtendimentoIniciado(
      atendimentoId: r.atendimentoId,
      jaExistia: r.jaExistia,
    );
  }

  @override
  Future<void> definirValorCampo({
    required int atendimentoId,
    required int campoId,
    required String valorJson,
  }) async {
    await _client.setMyValorCampo(
      proto.SetMyValorCampoRequest(
        atendimentoId: atendimentoId,
        campoId: Int64(campoId),
        valorJson: valorJson,
      ),
    );
  }

  @override
  Future<void> moveAtendimentoEtapa({
    required int atendimentoId,
    required int etapaDestinoId,
    String motivo = '',
  }) async {
    await _client.moveAtendimentoEtapa(
      proto.MoveAtendimentoEtapaRequest(
        atendimentoId: atendimentoId,
        etapaDestinoId: etapaDestinoId,
        motivo: motivo,
      ),
    );
  }

  @override
  Future<int> sendOutboundMessage({
    required int atendimentoId,
    required String conteudo,
    String tipo = 'texto',
    int? mensagemCitadaId,
  }) async {
    // NUNCA logar `conteudo` (PII) — só trafega no corpo da chamada RPC.
    final resp = await _client.sendOutboundMessage(
      proto.SendOutboundMessageRequest(
        atendimentoId: atendimentoId,
        conteudo: conteudo,
        tipo: tipo,
        mensagemCitadaId: mensagemCitadaId,
      ),
    );
    return resp.messageId;
  }

  @override
  Future<int> enviarMidia({
    required int atendimentoId,
    required String nomeArquivo,
    required String mimetype,
    required List<int> bytes,
    String legenda = '',
    bool ehPtt = false,
    void Function(double progresso)? aoProgredir,
  }) async {
    // 1. Onde subir. O servidor valida tipo, tamanho e quota ANTES de assinar —
    // se o arquivo não pode entrar, o atendente descobre agora, não depois de
    // esperar a barra encher.
    final autorizacao = await _client.solicitarUploadMidia(
      proto.SolicitarUploadMidiaRequest(
        atendimentoId: atendimentoId,
        nomeArquivo: nomeArquivo,
        mimetype: mimetype,
        bytes: Int64(bytes.length),
      ),
    );
    aoProgredir?.call(0);

    // 2. PUT direto no bucket.
    //
    // O `Content-Type` TEM de ser exatamente o que foi assinado — vem no
    // `content_type` da resposta, e não do que escolhemos aqui. Divergir faz o
    // R2 responder 403 sem explicar, e o sintoma na tela é "falhou" sem motivo.
    final resposta = await _http.put(
      Uri.parse(autorizacao.urlUpload),
      headers: {'Content-Type': autorizacao.contentType},
      body: bytes,
    );
    if (resposta.statusCode < 200 || resposta.statusCode >= 300) {
      // Sem a URL na mensagem: é credencial de escrita no bucket.
      throw FalhaUploadMidia(
        'o envio do arquivo falhou (HTTP ${resposta.statusCode})',
      );
    }
    aoProgredir?.call(1);

    // 3. Confirmar. É aqui que o servidor confere o CONTEÚDO do que subiu e põe
    // a mensagem na conversa.
    final confirmacao = await _client.enviarMidiaAtendimento(
      proto.EnviarMidiaAtendimentoRequest(
        atendimentoId: atendimentoId,
        chave: autorizacao.chave,
        mimetype: mimetype,
        nomeArquivo: nomeArquivo,
        legenda: legenda,
        isPtt: ehPtt,
      ),
    );
    return confirmacao.messageId;
  }

  @override
  Future<void> marcarRevisado({required int atendimentoId}) async {
    await _client.marcarRevisado(
      proto.MarcarRevisadoRequest(atendimentoId: atendimentoId),
    );
  }

  @override
  Future<ContatoDaConversa> obterContatoDoAtendimento({
    required int atendimentoId,
    bool forcar = false,
  }) async {
    final resp = await _client.obterContatoDoAtendimento(
      proto.ObterContatoDoAtendimentoRequest(
        atendimentoId: atendimentoId,
        forcar: forcar,
      ),
    );
    return ContatoDaConversa(
      contatoId: resp.contatoId,
      nome: resp.nome,
      telefone: resp.telefone,
      fotoUrl: resp.fotoUrl,
      email: resp.email,
      nomePerfilWhatsapp: resp.nomePerfilWhatsapp,
      cargo: resp.cargo,
      segmento: resp.segmento,
      observacoes: resp.observacoes,
      setor: resp.setor,
      outrosEmails: [
        for (final e in resp.emails)
          if (!e.principal) e.email,
      ],
      clienteId: resp.clienteId,
      clienteNome: resp.clienteNome,
      // Servidor anterior à lista: só a principal.
      empresas: resp.empresas.isEmpty && resp.clienteId > 0
          ? [
              EmpresaDaConversa(
                clienteId: resp.clienteId,
                nome: resp.clienteNome,
                principal: true,
              ),
            ]
          : [
              for (final (i, e) in resp.empresas.indexed)
                EmpresaDaConversa(
                  clienteId: e.clienteId,
                  nome: e.nome,
                  // A primeira é a que vale, mesmo sem marca (a principal foi
                  // excluída).
                  principal: i == 0,
                ),
            ],
      camposPelaIa: resp.camposPelaIa.toList(),
      // Servidor anterior ao campo: todo contato tinha a IA ligada.
      iaAtiva: resp.hasIaAtiva() ? resp.iaAtiva : true,
    );
  }

  @override
  Future<List<EventoDaTimeline>> listarTimeline({
    required int atendimentoId,
  }) async {
    final resp = await _client.listarTimelineAtendimento(
      proto.ListarTimelineRequest(atendimentoId: atendimentoId),
    );
    return resp.eventos
        .map(
          (e) => EventoDaTimeline(
            tipo: e.tipo,
            quando: DateTime.fromMillisecondsSinceEpoch(e.quando.toInt()),
            descricao: e.descricao,
            autor: e.autor,
            automatico: e.automatico,
          ),
        )
        .toList();
  }

  @override
  Future<List<AtendimentoResumo>> listarAtendimentosDoContato({
    required int contatoId,
    int limit = 20,
  }) async {
    final resp = await _client.listarAtendimentosDoContato(
      proto.ListarAtendimentosDoContatoRequest(
        contatoId: contatoId,
        limit: limit,
      ),
    );
    return resp.atendimentos.map(_paraAtendimentoResumo).toList();
  }

  @override
  Future<void> removerNota({
    required int notaId,
    required int atendimentoId,
  }) async {
    await _client.removerNota(
      proto.RemoverNotaRequest(
        notaId: Int64(notaId),
        atendimentoId: atendimentoId,
      ),
    );
  }

  @override
  Future<Etiqueta> atualizarEtiqueta({
    required int id,
    required String nome,
    String cor = '',
    String descricao = '',
  }) async {
    final resp = await _client.updateEtiqueta(
      proto.UpdateEtiquetaRequest(
        id: Int64(id),
        nome: nome,
        cor: cor,
        descricao: descricao,
      ),
    );
    return _etiquetaDoProto(resp.etiqueta);
  }

  @override
  Future<void> desativarEtiqueta({required int id}) async {
    await _client.desativarEtiqueta(
      proto.DesativarEtiquetaRequest(id: Int64(id)),
    );
  }

  @override
  Future<bool> atribuirAtendimento({
    required int atendimentoId,
    int? atendenteId,
    bool devolverParaFila = false,
  }) async {
    final resp = await _client.atribuirAtendimento(
      proto.AtribuirAtendimentoRequest(
        atendimentoId: atendimentoId,
        // 0 no protobuf é "ausente", e é justamente o que significa "a mim".
        atendenteId: atendenteId ?? 0,
        devolverParaFila: devolverParaFila,
      ),
    );
    return resp.atribuido;
  }

  @override
  Future<void> definirPrioridade({
    required int atendimentoId,
    required String prioridade,
  }) async {
    await _client.definirPrioridade(
      proto.DefinirPrioridadeRequest(
        atendimentoId: atendimentoId,
        prioridade: prioridade,
      ),
    );
  }

  @override
  Future<String> transferirParaFluxo({
    required int atendimentoId,
    required int fluxoId,
  }) async {
    final resp = await _client.transferirParaFluxo(
      proto.TransferirParaFluxoRequest(
        atendimentoId: atendimentoId,
        fluxoId: fluxoId,
      ),
    );
    // O nome do fluxo de destino é o que a tela mostra na confirmação.
    return resp.transferido ? resp.fluxoNome : '';
  }

  @override
  Future<List<int>> exportarQuadro({
    String status = '',
    int? departamentoId,
    String busca = '',
    bool somenteMeus = false,
    bool somenteNaoLidos = false,
  }) async {
    final resp = await _client.exportarQuadro(
      proto.ExportarQuadroRequest(
        status: status,
        departamentoId: departamentoId ?? 0,
        busca: busca,
        somenteMeus: somenteMeus,
        somenteNaoLidos: somenteNaoLidos,
      ),
    );
    return resp.csv;
  }

  @override
  Future<bool> enviarPresenca({
    required int atendimentoId,
    String situacao = 'composing',
  }) async {
    final resp = await _client.enviarPresenca(
      proto.EnviarPresencaRequest(
        atendimentoId: atendimentoId,
        situacao: situacao,
      ),
    );
    return resp.enviado;
  }

  @override
  Future<PreferenciaDeSugestao> obterSugestaoEscrita({
    required int atendimentoId,
  }) async {
    final resp = await _client.obterSugestaoEscrita(
      proto.ObterSugestaoEscritaRequest(atendimentoId: atendimentoId),
    );
    return PreferenciaDeSugestao(
      disponivel: resp.disponivel,
      ligada: resp.ligada,
      origem: switch (resp.origem) {
        'conversa' => OrigemDaPreferencia.conversa,
        'usuario' => OrigemDaPreferencia.usuario,
        _ => OrigemDaPreferencia.empresa,
      },
      pausa: Duration(milliseconds: resp.pausaMs),
      minCaracteres: resp.minCaracteres,
      maxCaracteres: resp.maxCaracteres,
    );
  }

  @override
  Future<void> definirSugestaoEscrita({
    required bool ligada,
    int? atendimentoId,
  }) async {
    await _client.definirSugestaoEscrita(
      proto.DefinirSugestaoEscritaRequest(
        atendimentoId: atendimentoId ?? 0,
        ligada: ligada,
      ),
    );
  }

  /// Sugestão atrasada não serve: o prazo é um pouco maior que o do servidor.
  static const prazoDaSugestao = Duration(seconds: 5);

  @override
  Future<SugestaoDeEscrita> sugerirEscrita({
    required int atendimentoId,
    required String texto,
  }) async {
    final resp = await _client.sugerirEscrita(
      proto.SugerirEscritaRequest(atendimentoId: atendimentoId, texto: texto),
      options: proto.CallOptions(timeout: prazoDaSugestao),
    );
    return SugestaoDeEscrita(switch (resp.situacao) {
      'sugerida' => SituacaoDaSugestao.sugerida,
      'sem_mudanca' => SituacaoDaSugestao.semMudanca,
      'desligada' => SituacaoDaSugestao.desligada,
      'limite' => SituacaoDaSugestao.limite,
      'descartada' => SituacaoDaSugestao.descartada,
      _ => SituacaoDaSugestao.indisponivel,
    }, resp.sugestao);
  }

  @override
  Future<List<MidiaMensagem>> listarMidias({
    required int atendimentoId,
    int limit = 50,
    int offset = 0,
  }) async {
    final resp = await _client.listarMidiasAtendimento(
      proto.ListarMidiasAtendimentoRequest(
        atendimentoId: atendimentoId,
        limit: limit,
        offset: offset,
      ),
    );
    return resp.midias.map(_paraMidia).toList();
  }

  @override
  Future<List<DestinoDeEncaminhamento>> listarDestinosEncaminhamento({
    required int mensagemId,
    String busca = '',
  }) async {
    final resp = await _client.listarDestinosEncaminhamento(
      proto.ListarDestinosEncaminhamentoRequest(
        mensagemId: mensagemId,
        busca: busca,
      ),
    );
    return [
      for (final d in resp.destinos)
        DestinoDeEncaminhamento(
          atendimentoId: d.atendimentoId,
          nome: d.contatoNome,
          telefone: d.contatoTelefone,
          empresa: d.contatoEmpresa,
          variosNumeros: d.contatoVariosNumeros,
          fotoUrl: d.contatoFotoUrl,
          status: d.status,
          atendente: d.atendenteNome,
        ),
    ];
  }

  @override
  Future<List<ResultadoDoEncaminhamento>> encaminharMensagens({
    required List<int> mensagemIds,
    required List<int> atendimentoIds,
    required String actionId,
    String? legenda,
  }) async {
    final resultados = legenda != null
        ? (await _client.encaminharMidia(
            proto.EncaminharMidiaRequest(
              mensagemId: mensagemIds.single,
              atendimentoIds: atendimentoIds,
              legenda: legenda,
              actionId: actionId,
            ),
          )).resultados
        : (await _client.encaminharMensagens(
            proto.EncaminharMensagensRequest(
              mensagemIds: mensagemIds,
              atendimentoIds: atendimentoIds,
              actionId: actionId,
            ),
          )).resultados;
    return [
      for (final r in resultados)
        ResultadoDoEncaminhamento(
          atendimentoId: r.atendimentoId,
          aceito: r.aceito,
          // Servidor anterior ao encaminhamento múltiplo só manda `messageId`.
          mensagemIds: r.messageIds.isNotEmpty
              ? List.unmodifiable(r.messageIds)
              : [if (r.messageId > 0) r.messageId],
          motivo: r.motivo,
        ),
    ];
  }

  @override
  Stream<AtendimentoEvento> streamAtendimentos() {
    // O erro do stream sobe cru: quem trata queda de conexão é a apresentação
    // (backoff exponencial + jitter), e ela decide com base no erro original.
    return _client
        .streamAtendimentos(proto.StreamAtendimentosRequest())
        .map(_paraAtendimentoEvento);
  }

  static AtendimentoResumo _paraAtendimentoResumo(proto.AtendimentoResumo a) =>
      AtendimentoResumo(
        id: a.id,
        contatoId: a.contatoId,
        status: a.status,
        departamentoId: a.departamentoId > 0 ? a.departamentoId : null,
        fluxoAtendimentoId: a.fluxoAtendimentoId > 0
            ? a.fluxoAtendimentoId
            : null,
        etapaAtualId: a.etapaAtualId > 0 ? a.etapaAtualId : null,
        assunto: a.assunto,
        prioridade: a.prioridade,
        atendenteHumanoId: a.atendenteHumanoId > 0 ? a.atendenteHumanoId : null,
        dataInicio: DateTime.fromMillisecondsSinceEpoch(a.dataInicio.toInt()),
        dataUltimaMensagem: a.dataUltimaMensagem.toInt() > 0
            ? DateTime.fromMillisecondsSinceEpoch(a.dataUltimaMensagem.toInt())
            : null,
        sentimentoNota: a.hasSentimentoNota() ? a.sentimentoNota : null,
        sentimentoLabel: a.hasSentimentoLabel() ? a.sentimentoLabel : null,
        naoLidas: a.naoLidas,
        contatoNome: a.contatoNome,
        contatoTelefone: a.contatoTelefone,
        contatoFotoUrl: a.contatoFotoUrl,
        contatoEmpresa: a.contatoEmpresa,
        contatoVariosNumeros: a.contatoVariosNumeros,
        revisaoPendente: a.revisaoPendente,
        ultimaMensagem: a.ultimaMensagem,
        ultimaMensagemTipo: a.ultimaMensagemTipo,
        ultimaMensagemRemetente: a.ultimaMensagemRemetente,
        atendenteNome: a.atendenteNome,
      );

  static MensagemThread _paraMensagemThread(proto.MensagemThread m) =>
      MensagemThread(
        id: m.id,
        atendimentoId: m.atendimentoId,
        tipo: m.tipo,
        conteudo: m.conteudo,
        remetente: m.remetente,
        timestamp: DateTime.fromMillisecondsSinceEpoch(m.timestamp.toInt()),
        statusEnvio: m.statusEnvio,
        geradoPorIa: m.geradoPorIa,
        resumoMidia: m.hasResumoMidia() ? m.resumoMidia : null,
        analiseMidia: m.hasAnaliseMidia() ? m.analiseMidia : null,
        midia: m.hasMidia() ? _paraMidia(m.midia) : null,
        entregueEm: m.hasDataEntregue()
            ? DateTime.fromMillisecondsSinceEpoch(m.dataEntregue.toInt())
            : null,
        lidaEm: m.hasDataLida()
            ? DateTime.fromMillisecondsSinceEpoch(m.dataLida.toInt())
            : null,
        // A citação só existe completa: sem o id não há para onde rolar, e sem
        // preview não há o que desenhar. Meia citação é pior que nenhuma.
        citacao: m.hasMensagemCitadaId() && m.hasCitadaPreview()
            ? CitacaoMensagem(
                mensagemId: m.mensagemCitadaId,
                remetente: m.hasCitadaRemetente() ? m.citadaRemetente : '',
                preview: m.citadaPreview,
              )
            : null,
        // P8 — reação é atributo da mensagem reagida, não bolha nova.
        reacoes: [
          for (final r in m.reacoes) ReacaoDaMensagem(emoji: r.emoji, de: r.de),
        ],
        metadados: _metadados(m),
        encaminhada: m.encaminhada,
      );

  /// P8 — o JSON cru que acompanha enquete, lista, botões e contato.
  ///
  /// JSON quebrado vira mapa vazio em vez de derrubar a conversa: o campo é
  /// decoração da bolha, e nenhuma decoração vale a tela inteira.
  static Map<String, dynamic> _metadados(proto.MensagemThread m) {
    if (!m.hasMetadadosJson() || m.metadadosJson.isEmpty) return const {};
    try {
      final decodificado = jsonDecode(m.metadadosJson);
      return decodificado is Map<String, dynamic> ? decodificado : const {};
    } on FormatException {
      return const {};
    }
  }

  static MidiaMensagem _paraMidia(proto.MidiaMensagem m) => MidiaMensagem(
    tipo: TipoMidia.doServidor(m.kind),
    urlAssinada: m.urlAssinada,
    mimetype: m.mimetype,
    nomeArquivo: m.filename,
    tamanhoBytes: m.sizeBytes.toInt(),
    segundos: m.hasSeconds() ? m.seconds : null,
    ehPtt: m.hasIsPtt() && m.isPtt,
    miniaturaUrl: m.miniaturaUrl,
    // P1.1-A (C17) — idade da URL assinada, para o chat não trocar a mídia
    // já exibida enquanto a URL antiga ainda vale.
    obtidaEm: DateTime.now(),
  );

  static AtendimentoEvento _paraAtendimentoEvento(proto.AtendimentoEvent e) {
    Map<String, Object?> payload;
    try {
      final decoded = jsonDecode(e.payload);
      payload = decoded is Map<String, Object?> ? decoded : <String, Object?>{};
    } catch (_) {
      payload = <String, Object?>{};
    }
    return AtendimentoEvento(
      tipo: e.eventType,
      tenantId: e.tenantId,
      payload: payload,
    );
  }

  @override
  Future<void> setAtendimentoStatus({
    required int atendimentoId,
    required String status,
    String motivo = '',
  }) async {
    await _client.setAtendimentoStatus(
      proto.SetAtendimentoStatusRequest(
        atendimentoId: atendimentoId,
        status: status,
        motivo: motivo,
      ),
    );
  }

  @override
  Future<List<FluxoDoQuadro>> listFluxos() async {
    final resp = await _client.listMyFluxos(proto.ListMyFluxosRequest());
    return resp.fluxos
        .where((f) => f.ativo)
        .map(
          (f) => FluxoDoQuadro(
            id: f.id,
            nome: f.nome,
            departamentoNome: f.departamentoNome,
          ),
        )
        .toList();
  }

  @override
  Future<List<ColunaDoQuadro>> listColunas(int fluxoId) async {
    final resp = await _client.listMyEtapasFluxo(
      proto.MyFluxoIdRequest(id: fluxoId),
    );
    return resp.etapas
        .map(
          (e) => ColunaDoQuadro(
            id: e.id,
            nome: e.nome,
            cor: e.cor,
            ordem: e.ordem,
            tipo: e.tipoEtapa,
          ),
        )
        .toList();
  }

  @override
  Future<FichaAtendimento> getFicha(int atendimentoId) async {
    final resp = await _client.getDetalheAtendimento(
      proto.AtendimentoIdRequest(atendimentoId: atendimentoId),
    );
    return FichaAtendimento(
      catalogo: resp.catalogo.map(_etiquetaDoProto).toList(),
      aplicadas: resp.etiquetas.map(_etiquetaDoProto).toList(),
      notas: resp.notas
          .map(
            (n) => Nota(
              id: n.id.toInt(),
              texto: n.texto,
              criadoEm: DateTime.fromMillisecondsSinceEpoch(n.criadoEm.toInt()),
            ),
          )
          .toList(),
      botPodeAtender: resp.botPodeAtender,
      campos: resp.campos.map(_valorCampoDoProto).toList(),
      dadosDoContato: {for (final d in resp.dadosDoContato) d.chave: d.valor},
      analise: analiseDoProto(resp),
    );
  }

  @override
  Future<void> criarEtiqueta({
    required String nome,
    required String cor,
  }) async {
    await _client.createEtiqueta(
      proto.CreateEtiquetaRequest(nome: nome, cor: cor),
    );
  }

  @override
  Future<void> alternarEtiqueta({
    required int atendimentoId,
    required int etiquetaId,
    required bool aplicar,
  }) async {
    await _client.alternarEtiqueta(
      proto.AlternarEtiquetaRequest(
        atendimentoId: atendimentoId,
        etiquetaId: Int64(etiquetaId),
        aplicar: aplicar,
      ),
    );
  }

  @override
  Future<int> marcarAtendimentoLido(int atendimentoId) async {
    final resp = await _client.marcarAtendimentoLido(
      proto.MarcarAtendimentoLidoRequest(atendimentoId: atendimentoId),
    );
    return resp.marcadas;
  }

  @override
  Future<void> definirBotDaConversa({
    required int atendimentoId,
    required bool habilitado,
  }) async {
    await _client.definirBotDaConversa(
      proto.DefinirBotDaConversaRequest(
        atendimentoId: atendimentoId,
        habilitado: habilitado,
      ),
    );
  }

  @override
  Future<void> ignorarNumero({
    required String nome,
    required String telefone,
  }) async {
    await _client.criarNumeroIgnorado(
      proto.CriarNumeroIgnoradoRequest(nome: nome, telefone: telefone),
    );
  }

  @override
  Future<ClienteDaConversa> obterCliente({required int clienteId}) async {
    final resp = await _client.getMyCliente(
      proto.MyClienteIdRequest(id: clienteId),
    );
    return _clienteDoProto(resp.cliente);
  }

  @override
  Future<int> salvarCliente({required ClienteDaConversa dados}) async {
    final pd = _dadosDoClienteProto(dados);
    if (dados.id > 0) {
      await _client.updateMyCliente(
        proto.UpdateMyClienteRequest(id: dados.id, dados: pd),
      );
      return dados.id;
    }
    final resp = await _client.createMyCliente(
      proto.CreateMyClienteRequest(dados: pd),
    );
    return resp.cliente.id;
  }

  @override
  Future<void> vincularContatoCliente({
    required int clienteId,
    required int contatoId,
    required bool vincular,
  }) async {
    await _client.vincularMyContatoCliente(
      proto.VincularMyContatoClienteRequest(
        clienteId: clienteId,
        contatoId: contatoId,
        vincular: vincular,
      ),
    );
  }

  @override
  Future<List<ClienteDaConversa>> buscarClientes({
    required String busca,
  }) async {
    final resp = await _client.listMyClientes(
      proto.ListMyClientesRequest(busca: busca, limite: 20),
    );
    return resp.clientes.map(_clienteDoProto).toList();
  }

  @override
  Future<void> criarNota({
    required int atendimentoId,
    required String texto,
  }) async {
    // NUNCA logar `texto` (PII) — só trafega no corpo da chamada.
    await _client.createNota(
      proto.CreateNotaRequest(atendimentoId: atendimentoId, texto: texto),
    );
  }
}

/// Converte a etiqueta do contrato no modelo de domínio.
Etiqueta _etiquetaDoProto(proto.Etiqueta e) => Etiqueta(
  id: e.id.toInt(),
  nome: e.nome,
  cor: e.cor,
  descricao: e.descricao,
  ativo: e.ativo,
  aplicadaPelaIa: e.aplicadaPelaIa,
);

/// Um campo do cartão, do protobuf para o domínio (N9 E13).
ValorCampo _valorCampoDoProto(proto.ValorCampoDoAtendimento c) => ValorCampo(
  campoId: c.campoId.toInt(),
  slug: c.slug,
  nome: c.nome,
  descricao: c.descricao,
  tipo: c.tipo,
  opcoes: c.opcoes
      .map((o) => (id: o.id, rotulo: o.rotulo))
      .toList(growable: false),
  obrigatorio: c.obrigatorio,
  valorJson: c.valorJson,
  origem: c.origem,
  confianca: c.confianca,
  editadoPorHumano: c.editadoPorHumano,
);

ClienteDaConversa _clienteDoProto(proto.MyCliente c) {
  final d = c.dados;
  return ClienteDaConversa(
    id: c.id,
    nomeFantasia: d.nomeFantasia,
    razaoSocial: d.razaoSocial,
    tipo: d.tipo,
    cnpj: d.cnpj,
    cpf: d.cpf,
    telefone: d.telefone,
    site: d.site,
    segmento: d.ramoAtividade,
    cargoResponsavel: d.cargoResponsavel,
    email: d.email,
    observacoes: d.observacoes,
    cep: d.cep,
    logradouro: d.logradouro,
    numero: d.numero,
    complemento: d.complemento,
    bairro: d.bairro,
    cidade: d.cidade,
    uf: d.uf,
    camposPelaIa: d.camposPelaIa.toList(),
  );
}

proto.DadosMyCliente _dadosDoClienteProto(ClienteDaConversa d) =>
    proto.DadosMyCliente(
      nomeFantasia: d.nomeFantasia,
      razaoSocial: d.razaoSocial,
      tipo: d.tipo,
      cnpj: d.cnpj,
      cpf: d.cpf,
      telefone: d.telefone,
      site: d.site,
      ramoAtividade: d.segmento,
      cargoResponsavel: d.cargoResponsavel,
      email: d.email,
      observacoes: d.observacoes,
      cep: d.cep,
      logradouro: d.logradouro,
      numero: d.numero,
      complemento: d.complemento,
      bairro: d.bairro,
      cidade: d.cidade,
      uf: d.uf,
    );
