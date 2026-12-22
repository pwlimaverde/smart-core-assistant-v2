import 'dart:async';

import 'package:operacional_module/src/features/atendimento/domain/parameters/iniciar_atendimento_parameters.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_iniciado.dart';
import 'package:operacional_module/src/features/atendimento/data/datasources/atendimento_datasources.dart';
import 'package:operacional_module/src/features/atendimento/data/repositories/atendimento_repositories.dart';
import 'package:operacional_module/src/features/atendimento/data/streams/atendimento_evento_stream_impl.dart';
import 'package:operacional_module/src/features/atendimento/domain/gateways/atendimento_gateway.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_evento.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/atendimento_resumo.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/mensagem_thread.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/ficha.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/midia_mensagem.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/quadro.dart';
import 'package:operacional_module/src/features/atendimento/domain/streams/atendimento_evento_stream.dart';
import 'package:operacional_module/src/features/atendimento/domain/usecases/atendimento_usecases.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/evento_timeline.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/contato_da_conversa.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/encaminhamento.dart';
import 'package:operacional_module/src/features/atendimento/domain/parameters/encaminhamento_parameters.dart';
import 'package:operacional_module/src/features/atendimento/domain/model/sugestao_escrita.dart';

/// Gateway falso: substitui a plataforma (gRPC-Web ou motor local) por dados em
/// memória. Como é o **único** ponto trocado, os testes que o usam exercitam a
/// cadeia real acima dele — datasource, `mapError` do repositório e `process` do
/// usecase.
final class FakeAtendimentoGateway implements AtendimentoGateway {
  List<AtendimentoResumo> fila;
  List<MensagemThread> thread;
  int messageId;

  /// Exceção a lançar na próxima chamada de cada operação (`null` = sucesso).
  Object? erroList;
  Object? erroThread;
  Object? erroMove;
  Object? erroSend;
  Object? erroStatus;
  Object? erroColunas;

  int chamadasList = 0;

  /// P1 — último recorte pedido ao gateway.
  String ultimaBusca = '';
  bool ultimoSomenteMeus = false;
  bool ultimoSomenteNaoLidos = false;
  int chamadasThread = 0;

  /// P2 — cursor recebido na última chamada e a página antiga a devolver.
  int? ultimoBeforeId;
  List<MensagemThread> anteriores = const [];

  /// P2 — a citação que a última mensagem enviada levava.
  int? ultimaCitacaoEnviada;
  int chamadasMove = 0;
  int chamadasSend = 0;
  int chamadasStatus = 0;

  /// C3 — o que `iniciarAtendimento` devolve, e o que ele recebeu.
  int atendimentoIniciadoId = 900;
  bool iniciarJaExistia = false;
  Object? erroIniciar;
  IniciarAtendimentoParameters? iniciarRecebido;
  int chamadasIniciar = 0;

  /// Colunas do quadro devolvidas por [listColunas].
  List<ColunaDoQuadro> colunas = const [];
  List<FluxoDoQuadro> fluxos = const [];

  /// Último status pedido — para verificar o repasse.
  String? statusRecebido;

  /// Ficha devolvida por [getFicha].
  FichaAtendimento ficha = const FichaAtendimento(
    catalogo: [],
    aplicadas: [],
    notas: [],
  );
  Object? erroFicha;
  int chamadasFicha = 0;

  /// Clientes que a busca por documento devolve.
  List<ClienteDaConversa> clientesDaBusca = const [];

  /// O que `obterCliente` devolve; sem ele, um cliente só com nome.
  ClienteDaConversa? clienteObtido;

  /// Últimos valores recebidos pelas escritas da ficha.
  String? notaRecebida;

  /// Último valor recebido por [definirBotDaConversa] — para verificar o repasse.
  bool? botDefinido;

  /// B6 — conversas marcadas como lidas, na ordem das chamadas.
  final List<int> lidosMarcados = [];
  (int, bool)? etiquetaAlternada;
  String? etiquetaCriada;

  /// Último `motivo` recebido pelo move — para verificar o repasse.
  String? motivoRecebido;

  final StreamController<AtendimentoEvento> eventos;

  FakeAtendimentoGateway({
    this.fila = const [],
    this.thread = const [],
    this.messageId = 1,
    StreamController<AtendimentoEvento>? eventos,
  }) : eventos = eventos ?? StreamController<AtendimentoEvento>.broadcast();

  @override
  Future<List<AtendimentoResumo>> listAtendimentos({
    String status = 'fila',
    int? departamentoId,
    int limit = 50,
    String busca = '',
    bool somenteMeus = false,
    bool somenteNaoLidos = false,
  }) async {
    chamadasList++;
    // P1 — guarda o recorte pedido para os testes de busca e filtros.
    ultimaBusca = busca;
    ultimoSomenteMeus = somenteMeus;
    ultimoSomenteNaoLidos = somenteNaoLidos;
    if (erroList != null) throw erroList!;
    return fila;
  }

  @override
  Future<List<MensagemThread>> getThread({
    required int atendimentoId,
    int limit = 50,
    int offset = 0,
    int? beforeId,
  }) async {
    chamadasThread++;
    // P2 — guarda o cursor pedido e responde a página antiga combinada, se o
    // teste tiver preparado uma.
    ultimoBeforeId = beforeId;
    if (erroThread != null) throw erroThread!;
    if (beforeId != null) return anteriores;
    return thread;
  }

  @override
  Future<void> moveAtendimentoEtapa({
    required int atendimentoId,
    required int etapaDestinoId,
    String motivo = '',
  }) async {
    chamadasMove++;
    motivoRecebido = motivo;
    if (erroMove != null) throw erroMove!;
  }

  @override
  Future<int> sendOutboundMessage({
    required int atendimentoId,
    required String conteudo,
    String tipo = 'texto',
    int? mensagemCitadaId,
  }) async {
    chamadasSend++;
    ultimaCitacaoEnviada = mensagemCitadaId;
    if (erroSend != null) throw erroSend!;
    return messageId;
  }

  /// N9/E1 — registra o que a tela pediu para enviar, sem tocar em rede.
  int chamadasEnviarMidia = 0;
  String? mimetypeEnviado;
  int bytesEnviados = 0;

  /// P2b — o áudio gravado sobe como `.m4a`, sem legenda.
  String? nomeArquivoEnviado;
  String? legendaEnviada;
  bool? pttEnviado;
  Object? erroEnviarMidia;

  /// Progresso reportado ao chamador, para o teste verificar que a barra chega
  /// ao fim (e não fica pendurada em 0).
  final List<double> progressosReportados = [];

  List<MidiaMensagem> midias = const [];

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
    chamadasEnviarMidia++;
    mimetypeEnviado = mimetype;
    nomeArquivoEnviado = nomeArquivo;
    legendaEnviada = legenda;
    pttEnviado = ehPtt;
    bytesEnviados = bytes.length;
    aoProgredir?.call(0);
    if (erroEnviarMidia != null) throw erroEnviarMidia!;
    aoProgredir?.call(1);
    return messageId;
  }

  /// P5 — a ficha completa.
  List<EventoDaTimeline> timeline = const [];
  final List<String> acoesDaFicha = [];

  /// Cadastro de contato e cliente, na ordem das chamadas.
  final List<String> acoesDoCadastro = [];

  /// P13 — o contato que o cabeçalho mostra, e quantas vezes pediram foto nova.
  ContatoDaConversa contato = const ContatoDaConversa(
    contatoId: 2,
    nome: 'Maria',
    telefone: '5511999998888',
    fotoUrl: '',
  );
  final List<bool> pedidosDeContato = [];

  /// P16 — atendimentos marcados como revisados.
  final List<int> revisados = [];

  @override
  Future<void> marcarRevisado({required int atendimentoId}) async =>
      revisados.add(atendimentoId);

  @override
  Future<void> ignorarNumero({
    required String nome,
    required String telefone,
  }) async {
    acoesDoCadastro.add('ignorarNumero:$nome:$telefone');
  }

  @override
  Future<ClienteDaConversa> obterCliente({required int clienteId}) async {
    acoesDoCadastro.add('obterCliente:$clienteId');
    return clienteObtido ??
        ClienteDaConversa(id: clienteId, nomeFantasia: 'Cliente $clienteId');
  }

  /// Segura a criação do cliente até ser completado (testa duplo clique).
  Completer<void>? travaSalvarCliente;

  /// Quando preenchido, o vínculo contato ↔ cliente falha com este erro.
  Object? erroVincular;

  /// Documento (CPF ou CNPJ) de cada cliente novo criado, na ordem.
  final List<String> documentosCriados = [];

  /// Id devolvido à próxima criação; cresce a cada uma (1, 2, 3...), então
  /// quem cria uma vez só continua recebendo 1.
  int proximoIdCriado = 1;

  @override
  Future<int> salvarCliente({required ClienteDaConversa dados}) async {
    acoesDoCadastro.add('salvarCliente:${dados.id}:${dados.nomeFantasia}');
    // Reserva id e documento antes da trava: a ordem é a do pedido.
    final novo = dados.id <= 0;
    final id = novo ? proximoIdCriado++ : dados.id;
    if (novo) {
      documentosCriados.add(dados.cpf.isNotEmpty ? dados.cpf : dados.cnpj);
    }
    final trava = travaSalvarCliente;
    if (trava != null) await trava.future;
    return id;
  }

  @override
  Future<void> vincularContatoCliente({
    required int clienteId,
    required int contatoId,
    required bool vincular,
  }) async {
    acoesDoCadastro.add('vincular:$clienteId:$contatoId:$vincular');
    if (erroVincular != null) throw erroVincular!;
  }

  /// Buscas seguradas por termo: a resposta só sai quando o teste completa
  /// (testa resposta antiga chegando depois da atual).
  final Map<String, Completer<List<ClienteDaConversa>>> buscasSeguradas = {};

  @override
  Future<List<ClienteDaConversa>> buscarClientes({
    required String busca,
  }) async {
    acoesDoCadastro.add('buscarClientes:$busca');
    final segurada = buscasSeguradas[busca];
    if (segurada != null) return segurada.future;
    return clientesDaBusca;
  }

  @override
  Future<ContatoDaConversa> obterContatoDoAtendimento({
    required int atendimentoId,
    bool forcar = false,
  }) async {
    pedidosDeContato.add(forcar);
    return contato;
  }

  @override
  Future<List<EventoDaTimeline>> listarTimeline({
    required int atendimentoId,
  }) async => timeline;

  @override
  Future<List<AtendimentoResumo>> listarAtendimentosDoContato({
    required int contatoId,
    int limit = 20,
  }) async => fila;

  @override
  Future<void> removerNota({
    required int notaId,
    required int atendimentoId,
  }) async {
    acoesDaFicha.add('removerNota:$notaId:$atendimentoId');
  }

  @override
  Future<Etiqueta> atualizarEtiqueta({
    required int id,
    required String nome,
    String cor = '',
    String descricao = '',
  }) async {
    acoesDaFicha.add('atualizarEtiqueta:$id:$nome');
    return Etiqueta(
      id: id,
      nome: nome,
      cor: cor,
      descricao: descricao,
      ativo: true,
    );
  }

  @override
  Future<void> desativarEtiqueta({required int id}) async {
    acoesDaFicha.add('desativarEtiqueta:$id');
  }

  /// P4 — o que a tela pediu ao quadro.
  final List<String> operacoesDoQuadro = [];
  bool atribuicaoAceita = true;
  List<int> csvDoQuadro = const [];

  @override
  Future<bool> atribuirAtendimento({
    required int atendimentoId,
    int? atendenteId,
    bool devolverParaFila = false,
  }) async {
    operacoesDoQuadro.add(
      devolverParaFila
          ? 'devolver:$atendimentoId'
          : 'atribuir:$atendimentoId:${atendenteId ?? 0}',
    );
    return atribuicaoAceita;
  }

  @override
  Future<void> definirPrioridade({
    required int atendimentoId,
    required String prioridade,
  }) async {
    operacoesDoQuadro.add('prioridade:$atendimentoId:$prioridade');
  }

  @override
  Future<String> transferirParaFluxo({
    required int atendimentoId,
    required int fluxoId,
  }) async {
    operacoesDoQuadro.add('fluxo:$atendimentoId:$fluxoId');
    return 'Suporte';
  }

  @override
  Future<List<int>> exportarQuadro({
    String status = '',
    int? departamentoId,
    String busca = '',
    bool somenteMeus = false,
    bool somenteNaoLidos = false,
  }) async {
    operacoesDoQuadro.add('exportar:$busca:$somenteMeus:$somenteNaoLidos');
    return csvDoQuadro;
  }

  /// P3 — presenças pedidas pela tela, na ordem.
  final List<String> presencasEnviadas = [];
  bool presencaEntregue = true;

  @override
  Future<bool> enviarPresenca({
    required int atendimentoId,
    String situacao = 'composing',
  }) async {
    presencasEnviadas.add(situacao);
    return presencaEntregue;
  }

  /// Plano 46 — a preferência que a conversa recebe e o que a tela pediu.
  PreferenciaDeSugestao preferenciaDeSugestao = const PreferenciaDeSugestao(
    disponivel: true,
    ligada: true,
  );
  Object? erroPreferenciaDeSugestao;
  final List<(int?, bool)> preferenciasDefinidas = [];
  final List<String> textosParaSugerir = [];
  Future<SugestaoDeEscrita> Function(String texto) aoSugerir = (_) async =>
      const SugestaoDeEscrita(SituacaoDaSugestao.semMudanca);

  @override
  Future<PreferenciaDeSugestao> obterSugestaoEscrita({
    required int atendimentoId,
  }) async {
    if (erroPreferenciaDeSugestao != null) throw erroPreferenciaDeSugestao!;
    return preferenciaDeSugestao;
  }

  @override
  Future<void> definirSugestaoEscrita({
    required bool ligada,
    int? atendimentoId,
  }) async {
    if (erroPreferenciaDeSugestao != null) throw erroPreferenciaDeSugestao!;
    preferenciasDefinidas.add((atendimentoId, ligada));
    preferenciaDeSugestao = PreferenciaDeSugestao(
      disponivel: true,
      ligada: ligada,
      origem: atendimentoId == null
          ? OrigemDaPreferencia.usuario
          : OrigemDaPreferencia.conversa,
    );
  }

  @override
  Future<SugestaoDeEscrita> sugerirEscrita({
    required int atendimentoId,
    required String texto,
  }) {
    textosParaSugerir.add(texto);
    return aoSugerir(texto);
  }

  @override
  Future<List<MidiaMensagem>> listarMidias({
    required int atendimentoId,
    int limit = 50,
    int offset = 0,
  }) async => midias;

  /// Encaminhamento: o que a busca devolve e o que cada pedido recebeu.
  Future<List<DestinoDeEncaminhamento>> Function(String busca) destinos = (
    _,
  ) async => const [];
  Object? erroDestinos;
  final List<String> buscasDeDestinos = [];

  /// Resultado do encaminhamento; padrão: todos aceitos, com as mensagens
  /// 100 + id, 200 + id e assim por diante.
  Future<List<ResultadoDoEncaminhamento>> Function(
    EncaminharMensagensParameters p,
  )?
  aoEncaminhar;
  Object? erroEncaminhar;
  final List<EncaminharMensagensParameters> encaminhamentos = [];

  @override
  Future<List<DestinoDeEncaminhamento>> listarDestinosEncaminhamento({
    required int mensagemId,
    String busca = '',
  }) async {
    buscasDeDestinos.add(busca);
    if (erroDestinos != null) throw erroDestinos!;
    return destinos(busca);
  }

  @override
  Future<List<ResultadoDoEncaminhamento>> encaminharMensagens({
    required List<int> mensagemIds,
    required List<int> atendimentoIds,
    required String actionId,
    String? legenda,
  }) async {
    final pedido = EncaminharMensagensParameters(
      mensagemIds: mensagemIds,
      atendimentoIds: atendimentoIds,
      actionId: actionId,
      legenda: legenda,
    );
    encaminhamentos.add(pedido);
    if (erroEncaminhar != null) throw erroEncaminhar!;
    if (aoEncaminhar case final responder?) return responder(pedido);
    return [
      for (final id in atendimentoIds)
        ResultadoDoEncaminhamento(
          atendimentoId: id,
          aceito: true,
          mensagemIds: [
            for (var i = 1; i <= mensagemIds.length; i++) i * 100 + id,
          ],
        ),
    ];
  }

  @override
  Future<void> setAtendimentoStatus({
    required int atendimentoId,
    required String status,
    String motivo = '',
  }) async {
    chamadasStatus++;
    statusRecebido = status;
    if (erroStatus != null) throw erroStatus!;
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
    chamadasIniciar++;
    iniciarRecebido = IniciarAtendimentoParameters(
      contatoId: contatoId,
      fluxoId: fluxoId,
      etapaInicialId: etapaInicialId,
      departamentoId: departamentoId,
      assunto: assunto,
      numeroId: numeroId,
    );
    if (erroIniciar != null) throw erroIniciar!;
    return AtendimentoIniciado(
      atendimentoId: atendimentoIniciadoId,
      jaExistia: iniciarJaExistia,
    );
  }

  /// N9 E13 — o que `definirValorCampo` recebeu.
  ({int campoId, String valorJson})? valorCampoRecebido;
  Object? erroValorCampo;

  @override
  Future<void> definirValorCampo({
    required int atendimentoId,
    required int campoId,
    required String valorJson,
  }) async {
    valorCampoRecebido = (campoId: campoId, valorJson: valorJson);
    if (erroValorCampo != null) throw erroValorCampo!;
  }

  @override
  Future<List<FluxoDoQuadro>> listFluxos() async => fluxos;

  @override
  Future<List<ColunaDoQuadro>> listColunas(int fluxoId) async {
    if (erroColunas != null) throw erroColunas!;
    return colunas;
  }

  @override
  Future<FichaAtendimento> getFicha(int atendimentoId) async {
    chamadasFicha++;
    if (erroFicha != null) throw erroFicha!;
    return ficha;
  }

  @override
  Future<void> criarEtiqueta({
    required String nome,
    required String cor,
  }) async {
    etiquetaCriada = nome;
    if (erroFicha != null) throw erroFicha!;
  }

  @override
  Future<int> marcarAtendimentoLido(int atendimentoId) async {
    lidosMarcados.add(atendimentoId);
    if (erroFicha != null) throw erroFicha!;
    return 1;
  }

  @override
  Future<void> definirBotDaConversa({
    required int atendimentoId,
    required bool habilitado,
  }) async {
    botDefinido = habilitado;
    if (erroFicha != null) throw erroFicha!;
    ficha = ficha.copyWith(botPodeAtender: habilitado);
  }

  @override
  Future<void> alternarEtiqueta({
    required int atendimentoId,
    required int etiquetaId,
    required bool aplicar,
  }) async {
    etiquetaAlternada = (etiquetaId, aplicar);
    if (erroFicha != null) throw erroFicha!;
  }

  @override
  Future<void> criarNota({
    required int atendimentoId,
    required String texto,
  }) async {
    notaRecebida = texto;
    if (erroFicha != null) throw erroFicha!;
  }

  /// Quantas vezes o stream realtime foi aberto (a 1ª + cada reconexão).
  int aberturasDoStream = 0;

  @override
  Stream<AtendimentoEvento> streamAtendimentos() {
    aberturasDoStream++;
    return eventos.stream;
  }
}

/// Monta os usecases reais sobre um [FakeAtendimentoGateway].
({
  IniciarAtendimentoUsecase iniciar,
  DefinirValorCampoUsecase definirValorCampo,
  ListAtendimentosUsecase list,
  GetThreadUsecase thread,
  EnviarPresencaUsecase presenca,
  AtribuirAtendimentoUsecase atribuir,
  RemoverNotaUsecase removerNota,
  AtualizarEtiquetaUsecase atualizarEtiqueta,
  DesativarEtiquetaUsecase desativarEtiqueta,
  DefinirPrioridadeUsecase prioridade,
  TransferirParaFluxoUsecase transferir,
  ExportarQuadroUsecase exportar,
  ListarMidiasUsecase midias,
  ListarDestinosEncaminhamentoUsecase destinos,
  EncaminharMensagensUsecase encaminhar,
  MoveAtendimentoEtapaUsecase move,
  SendOutboundMessageUsecase send,
  ListFluxosUsecase fluxos,
  ListColunasUsecase colunas,
  SetAtendimentoStatusUsecase status,
  GetFichaUsecase ficha,
  CriarEtiquetaUsecase criarEtiqueta,
  AlternarEtiquetaUsecase alternarEtiqueta,
  CriarNotaUsecase criarNota,
  DefinirBotDaConversaUsecase definirBot,
  MarcarAtendimentoLidoUsecase marcarLido,
  AtendimentoEventoStream eventos,
  ObterSugestaoEscritaUsecase obterSugestao,
  DefinirSugestaoEscritaUsecase definirSugestao,
  SugerirEscritaUsecase sugerirEscrita,
})
usecasesSobre(FakeAtendimentoGateway gateway) => (
  definirValorCampo: DefinirValorCampoUsecase(
    repository: DefinirValorCampoRepository(
      datasource: DefinirValorCampoDatasource(gateway: gateway),
    ),
  ),
  iniciar: IniciarAtendimentoUsecase(
    repository: IniciarAtendimentoRepository(
      datasource: IniciarAtendimentoDatasource(gateway: gateway),
    ),
  ),
  list: ListAtendimentosUsecase(
    repository: ListAtendimentosRepository(
      datasource: ListAtendimentosDatasource(gateway: gateway),
    ),
  ),
  thread: GetThreadUsecase(
    repository: GetThreadRepository(
      datasource: GetThreadDatasource(gateway: gateway),
    ),
  ),
  removerNota: RemoverNotaUsecase(
    repository: RemoverNotaRepository(
      datasource: RemoverNotaDatasource(gateway: gateway),
    ),
  ),
  atualizarEtiqueta: AtualizarEtiquetaUsecase(
    repository: AtualizarEtiquetaRepository(
      datasource: AtualizarEtiquetaDatasource(gateway: gateway),
    ),
  ),
  desativarEtiqueta: DesativarEtiquetaUsecase(
    repository: DesativarEtiquetaRepository(
      datasource: DesativarEtiquetaDatasource(gateway: gateway),
    ),
  ),
  atribuir: AtribuirAtendimentoUsecase(
    repository: AtribuirAtendimentoRepository(
      datasource: AtribuirAtendimentoDatasource(gateway: gateway),
    ),
  ),
  prioridade: DefinirPrioridadeUsecase(
    repository: DefinirPrioridadeRepository(
      datasource: DefinirPrioridadeDatasource(gateway: gateway),
    ),
  ),
  transferir: TransferirParaFluxoUsecase(
    repository: TransferirParaFluxoRepository(
      datasource: TransferirParaFluxoDatasource(gateway: gateway),
    ),
  ),
  exportar: ExportarQuadroUsecase(
    repository: ExportarQuadroRepository(
      datasource: ExportarQuadroDatasource(gateway: gateway),
    ),
  ),
  presenca: EnviarPresencaUsecase(
    repository: EnviarPresencaRepository(
      datasource: EnviarPresencaDatasource(gateway: gateway),
    ),
  ),
  destinos: ListarDestinosEncaminhamentoUsecase(
    repository: ListarDestinosEncaminhamentoRepository(
      datasource: ListarDestinosEncaminhamentoDatasource(gateway: gateway),
    ),
  ),
  encaminhar: EncaminharMensagensUsecase(
    repository: EncaminharMensagensRepository(
      datasource: EncaminharMensagensDatasource(gateway: gateway),
    ),
  ),
  midias: ListarMidiasUsecase(
    repository: ListarMidiasRepository(
      datasource: ListarMidiasDatasource(gateway: gateway),
    ),
  ),
  move: MoveAtendimentoEtapaUsecase(
    repository: MoveAtendimentoEtapaRepository(
      datasource: MoveAtendimentoEtapaDatasource(gateway: gateway),
    ),
  ),
  send: SendOutboundMessageUsecase(
    repository: SendOutboundMessageRepository(
      datasource: SendOutboundMessageDatasource(gateway: gateway),
    ),
  ),
  fluxos: ListFluxosUsecase(
    repository: ListFluxosRepository(
      datasource: ListFluxosDatasource(gateway: gateway),
    ),
  ),
  colunas: ListColunasUsecase(
    repository: ListColunasRepository(
      datasource: ListColunasDatasource(gateway: gateway),
    ),
  ),
  status: SetAtendimentoStatusUsecase(
    repository: SetAtendimentoStatusRepository(
      datasource: SetAtendimentoStatusDatasource(gateway: gateway),
    ),
  ),
  marcarLido: MarcarAtendimentoLidoUsecase(
    repository: MarcarAtendimentoLidoRepository(
      datasource: MarcarAtendimentoLidoDatasource(gateway: gateway),
    ),
  ),
  ficha: GetFichaUsecase(
    repository: GetFichaRepository(
      datasource: GetFichaDatasource(gateway: gateway),
    ),
  ),
  criarEtiqueta: CriarEtiquetaUsecase(
    repository: CriarEtiquetaRepository(
      datasource: CriarEtiquetaDatasource(gateway: gateway),
    ),
  ),
  alternarEtiqueta: AlternarEtiquetaUsecase(
    repository: AlternarEtiquetaRepository(
      datasource: AlternarEtiquetaDatasource(gateway: gateway),
    ),
  ),
  criarNota: CriarNotaUsecase(
    repository: CriarNotaRepository(
      datasource: CriarNotaDatasource(gateway: gateway),
    ),
  ),
  definirBot: DefinirBotDaConversaUsecase(
    repository: DefinirBotDaConversaRepository(
      datasource: DefinirBotDaConversaDatasource(gateway: gateway),
    ),
  ),
  eventos: AtendimentoEventoStreamImpl(gateway: gateway),
  obterSugestao: ObterSugestaoEscritaUsecase(
    repository: ObterSugestaoEscritaRepository(
      datasource: ObterSugestaoEscritaDatasource(gateway: gateway),
    ),
  ),
  definirSugestao: DefinirSugestaoEscritaUsecase(
    repository: DefinirSugestaoEscritaRepository(
      datasource: DefinirSugestaoEscritaDatasource(gateway: gateway),
    ),
  ),
  sugerirEscrita: SugerirEscritaUsecase(
    repository: SugerirEscritaRepository(
      datasource: SugerirEscritaDatasource(gateway: gateway),
    ),
  ),
);

/// Colunas de um quadro padrao (fila -> trabalho -> finalizacao).
List<ColunaDoQuadro> colunasDeTeste() => const [
  ColunaDoQuadro(
    id: 10,
    nome: 'Entrada',
    cor: '#6B7280',
    ordem: 1,
    tipo: 'fila',
  ),
  ColunaDoQuadro(
    id: 20,
    nome: 'Trabalhando',
    cor: '#3B82F6',
    ordem: 2,
    tipo: 'trabalho',
  ),
  ColunaDoQuadro(
    id: 30,
    nome: 'Fechado',
    cor: '#10B981',
    ordem: 3,
    tipo: 'finalizacao',
  ),
];

List<FluxoDoQuadro> fluxosDeTeste() => const [
  FluxoDoQuadro(id: 1, nome: 'Padrao', departamentoNome: 'Suporte'),
];

AtendimentoResumo atendimentoDeTeste({
  required int id,
  int? etapaAtualId,
  String prioridade = 'normal',
  DateTime? dataUltimaMensagem,
  bool revisaoPendente = false,
}) => AtendimentoResumo(
  revisaoPendente: revisaoPendente,
  id: id,
  contatoId: id,
  status: 'fila',
  etapaAtualId: etapaAtualId,
  assunto: 'Assunto $id',
  prioridade: prioridade,
  dataInicio: DateTime(2026, 1, 1),
  dataUltimaMensagem: dataUltimaMensagem,
);

MensagemThread mensagemDeTeste({
  required int id,
  required DateTime timestamp,
  String remetente = 'cliente',
  String conteudo = 'oi',
}) => MensagemThread(
  id: id,
  atendimentoId: 1,
  tipo: 'texto',
  conteudo: conteudo,
  remetente: remetente,
  timestamp: timestamp,
  statusEnvio: 'enviado',
  geradoPorIa: false,
);

/// Dois quadros nomeados, para o teste do seletor.
abstract final class FluxoDoQuadroDeTeste {
  static const suporte = FluxoDoQuadro(
    id: 1,
    nome: 'Padrão',
    departamentoNome: 'Suporte',
  );
  static const comercial = FluxoDoQuadro(
    id: 2,
    nome: 'Vendas',
    departamentoNome: 'Comercial',
  );
}
