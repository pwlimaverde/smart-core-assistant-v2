import 'dart:async';
import 'dart:developer' as developer;

import 'package:dependencies_module/dependencies_module.dart'
    show GetIt, LocalStorageService;
import 'package:design_system_module/design_system_module.dart';
import 'package:file_picker/file_picker.dart';
import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:intl/intl.dart';
import 'package:get_it_module/get_it_module.dart';
import 'package:presentation_module/presentation_module.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/model/contato_da_conversa.dart';
import '../../domain/model/ficha.dart';
import '../../domain/model/encaminhamento.dart';
import '../../domain/model/mensagem_thread.dart';
import '../../domain/parameters/ficha_parameters.dart';
import '../../domain/parameters/presenca_parameters.dart';
import '../../domain/streams/atendimento_evento_stream.dart';
import '../../domain/usecases/atendimento_usecases.dart';
import '../controllers/chat_controller.dart';
import '../controllers/chat_state.dart';
import '../colagem/leitor_de_imagem_colada.dart';
import '../controllers/encaminhamento_controller.dart';
import '../correcao/corretor_ao_digitar.dart';
import '../correcao/ortografia_do_windows.dart';
import '../controllers/ficha_controller.dart';
import '../controllers/sugestao_escrita_controller.dart';
import '../controllers/vigia_de_encaminhamento.dart';
import '../controllers/vigia_de_retomada.dart';
import '../gravacao/gravador_de_audio.dart';
import '../widgets/atendimento_no_quadro.dart';
import '../widgets/avatar_do_contato.dart';
import '../widgets/barra_de_sugestao.dart';
import '../../domain/model/documentos_da_conversa.dart';
import '../widgets/chat_connection_badge.dart';
import '../widgets/chat_message_bubble.dart';
import '../widgets/controle_de_sugestao.dart';
import '../widgets/dialogo_encaminhar.dart';
import '../widgets/painel_ficha.dart';
import '../escrita_no_quadro.dart';

/// Largura da conversa ao lado do quadro (`--ws-chat-w`).
const larguraDaConversa = 460.0;

/// Largura do painel de informações (`--ws-info-w`).
const larguraDasInformacoes = 320.0;

/// O atendente já soube, neste aparelho, que o texto digitado vai à IA.
const chaveAvisoDeSugestao = 'sugestao_escrita_aviso_visto';

/// "0" = o atendente desligou a correção automática neste aparelho.
const chaveCorrecaoAutomatica = 'correcao_automatica';

/// Liga o `Esc` do quadro à escolha de mensagens da conversa aberta.
final class SelecaoDaConversa {
  /// Cancela a escolha em curso; nulo quando não há nenhuma.
  VoidCallback? cancelar;
}

/// A conversa de um atendimento, **sem moldura de tela**.
///
/// Separada da [ChatPage] para poder viver em dois lugares: como painel ao
/// lado do quadro, em janela larga, e como página inteira no celular. Era só
/// página, e por isso ler uma conversa custava sair do quadro e voltar — o
/// operador perdia de vista a fila que estava trabalhando.
///
/// Histórico + stream realtime + envio. Consome
/// `AtendimentoDataSource.streamAtendimentos` (via [ChatController]) com
/// reconexão automática (backoff exponencial + jitter) e mostra o estado da
/// conexão ([ChatConnectionBadge]).
///
/// À direita fica o painel de informações ([PainelFicha]): quem é o contato,
/// o estado do atendimento, etiquetas, campos, arquivos e anotações — tudo o
/// que se manipula num atendimento, aberto junto com a conversa.
///
/// Cada abertura tem [ChatController] próprio, fechado (stream cancelado) no
/// descarte. Trocar de atendimento no painel **recria** o widget — ver a
/// `ValueKey` em quem o usa —, o que garante um stream por conversa em vez de
/// um controller reaproveitado apontando para a anterior.
class PainelDeConversa extends StatefulWidget {
  final int atendimentoId;

  /// Mostrado no topo quando a conversa está embutida no quadro; no celular a
  /// `AppBar` da [ChatPage] já cumpre esse papel e isto vem nulo.
  final VoidCallback? aoFechar;

  /// Se o painel de informações está à vista. Vem de fora para que o quadro
  /// o abra no clique do cartão e pelo atalho `i`; sem ele, o painel cuida do
  /// próprio estado e começa fechado.
  final ValueNotifier<bool>? detalhesAbertos;

  /// Onde o painel deixa como cancelar a escolha de mensagens; ver
  /// [SelecaoDaConversa]. Falta fora do quadro.
  final SelecaoDaConversa? selecao;

  /// Recolhe a conversa para a mini-barra do quadro (modo "Kanban" da v1).
  final VoidCallback? aoMinimizar;

  /// Dá à conversa a tela inteira (modo "Atendimento" da v1).
  final VoidCallback? aoExpandir;

  /// O cartão e as ações do quadro — status, prioridade, dono, transferência.
  /// Falta quando a conversa foi aberta fora do quadro.
  final AtendimentoNoQuadro? noQuadro;

  /// Abre outra conversa no quadro, a partir do aviso de entrega que falhou.
  /// Sem ele, a conversa abre em tela cheia.
  final void Function(int atendimentoId)? aoAbrirConversa;

  /// P2b — de onde vem o gravador de áudio. Nulo no app (usa o microfone de
  /// verdade); os testes passam um com o `AudioRecorder` falso.
  @visibleForTesting
  final GravadorDeAudio Function()? criarGravador;

  /// P3 — de onde vem a imagem colada com Ctrl+V. Nulo no app (lê a área de
  /// transferência de verdade); os testes passam um leitor falso.
  @visibleForTesting
  final LeitorDeImagemColada? leitorDeImagem;

  const PainelDeConversa({
    super.key,
    required this.atendimentoId,
    this.aoFechar,
    this.detalhesAbertos,
    this.selecao,
    this.aoMinimizar,
    this.aoExpandir,
    this.noQuadro,
    this.aoAbrirConversa,
    this.criarGravador,
    this.leitorDeImagem,
  });

  @override
  State<PainelDeConversa> createState() => _PainelDeConversaState();
}

class _PainelDeConversaState extends State<PainelDeConversa> {
  late final ChatController _controller;
  late final FichaController _ficha;
  final _inputController = TextEditingController();

  /// Plano 46 — a sugestão de escrita; nula onde o recurso não foi registrado.
  SugestaoEscritaController? _sugestao;

  /// Plano 46 — a correção automática local. Não usa IA nem tem custo: nasce
  /// ligada e a escolha é do aparelho.
  final _corretor = CorretorAoDigitar();

  /// Plano 46 — o sublinhado de erros, só no app Windows.
  final _ortografia = OrtografiaDoCampo.criar();
  late bool _correcaoLigada = _guarda?.read(chaveCorrecaoAutomatica) != '0';

  LocalStorageService? get _guarda =>
      GetIt.instance.isRegistered<LocalStorageService>()
      ? inject<LocalStorageService>()
      : null;

  void _alternarCorrecao() {
    setState(() => _correcaoLigada = !_correcaoLigada);
    unawaited(
      _guarda?.write(chaveCorrecaoAutomatica, _correcaoLigada ? '1' : '0'),
    );
  }

  /// B6 — para saber se o fim da conversa está à vista.
  final _rolagem = ScrollController();

  /// O estado dos detalhes quando ninguém de fora o controla.
  late final ValueNotifier<bool> _detalhesProprios = ValueNotifier(false);
  ValueNotifier<bool> get _detalhes =>
      widget.detalhesAbertos ?? _detalhesProprios;

  /// Escolhendo mensagens para encaminhar.
  bool _selecionando = false;

  /// Mensagens escolhidas para encaminhar, por id. Guarda a mensagem, e não só
  /// o id: uma recarga pode tirar da lista o histórico antigo já escolhido.
  final _escolhidas = <int, MensagemThread>{};

  /// A aba do compositor: mensagem ao contato ou nota interna.
  bool _modoNota = false;

  /// P13 — com quem é a conversa (nome, telefone e foto atualizados).
  ContatoDaConversa? _contato;

  /// P6 — uma recarga do contato por foto quebrada, no máximo. A recarga não
  /// força o provedor (a foto vem do R2; o servidor agenda a sincronização
  /// sozinho): só traz uma URL assinada nova. Se ela também falhar, ficam as
  /// iniciais — o [AvatarDoContato] não pede de novo pelo mesmo objeto.
  bool _jaPediuFotoNova = false;

  /// P6 — `contato.foto_atualizada` vindo do stream do chat.
  StreamSubscription<int>? _contatoAtualizado;

  /// P2a — (mensagem, URL) cuja mídia já pediu recarga por estar vencida.
  /// Uma recarga por mensagem: se a URL que voltar ainda falhar, a bolha fica
  /// em "indisponível" em vez de recarregar em laço. A URL entra só pelo hash
  /// — é credencial — e uma URL nova (recarga trouxe outra) pode pedir de novo.
  final _midiasQuePediramRecarga = <(int, int)>{};

  void _aoMidiaExpirada(MensagemThread mensagem) {
    final midia = mensagem.midia;
    if (midia == null) return;
    if (!_midiasQuePediramRecarga.add((
      mensagem.id,
      midia.urlAssinada.hashCode,
    ))) {
      return;
    }
    developer.log(
      'mídia indisponível; pedindo recarga da conversa',
      name: 'operacional_module.midia',
      level: 500,
      error: 'tipo=${midia.tipo.name} mimetype=${midia.mimetype}',
    );
    _controller.recarregar(motivo: 'midia_expirada');
  }

  @override
  void initState() {
    super.initState();
    _controller = ChatController(
      getThreadUsecase: inject(),
      sendUsecase: inject(),
      eventos: inject(),
      // B6 — opcional: onde o usecase não foi registrado (testes de tela, app
      // sem a rota), a conversa abre e só não marca a leitura.
      marcarLidoUsecase:
          GetIt.instance.isRegistered<MarcarAtendimentoLidoUsecase>()
          ? inject<MarcarAtendimentoLidoUsecase>()
          : null,
      // P3 — mesmo critério: nos testes de tela o usecase não está registrado,
      // e a conversa tem de abrir assim mesmo.
      presencaUsecase: GetIt.instance.isRegistered<EnviarPresencaUsecase>()
          ? inject<EnviarPresencaUsecase>()
          : null,
      // Retomada da suspensão: só o app registra o vigia.
      retomadas: GetIt.instance.isRegistered<VigiaDeRetomada>()
          ? inject<VigiaDeRetomada>().retomadas
          : null,
    );
    // Controller próprio: a ficha pode falhar sem derrubar a conversa, e um
    // estado só levaria as mensagens junto com o painel.
    _ficha = FichaController(
      carregar: inject(),
      criarEtiqueta: inject(),
      alternar: inject(),
      criarNota: inject(),
      definirBot: inject(),
      definirValorCampo: inject(),
      // P5 — mesmo critério dos demais opcionais: sem registro, a ficha abre
      // e só não oferece excluir nota nem editar etiqueta.
      removerNota: GetIt.instance.isRegistered<RemoverNotaUsecase>()
          ? inject<RemoverNotaUsecase>()
          : null,
      atualizarEtiqueta: GetIt.instance.isRegistered<AtualizarEtiquetaUsecase>()
          ? inject<AtualizarEtiquetaUsecase>()
          : null,
      desativarEtiqueta: GetIt.instance.isRegistered<DesativarEtiquetaUsecase>()
          ? inject<DesativarEtiquetaUsecase>()
          : null,
      obterCliente: GetIt.instance.isRegistered<ObterClienteUsecase>()
          ? inject<ObterClienteUsecase>()
          : null,
      salvarCliente: GetIt.instance.isRegistered<SalvarClienteUsecase>()
          ? inject<SalvarClienteUsecase>()
          : null,
      vincularCliente: GetIt.instance.isRegistered<VincularClienteUsecase>()
          ? inject<VincularClienteUsecase>()
          : null,
      buscarClientes: GetIt.instance.isRegistered<BuscarClientesUsecase>()
          ? inject<BuscarClientesUsecase>()
          : null,
      ignorarNumero: GetIt.instance.isRegistered<IgnorarNumeroUsecase>()
          ? inject<IgnorarNumeroUsecase>()
          : null,
    );
    _sugestao = _criarSugestao();
    unawaited(_sugestao?.carregar());
    _controller.abrir(widget.atendimentoId);
    _ficha.abrir(widget.atendimentoId);
    // P10 — a IA preencheu campo: a ficha aberta mostra sem precisar reabrir.
    _controller.camposAtualizados.addListener(_recarregarFicha);
    unawaited(_carregarContato());
    _contatoAtualizado = _controller.contatoAtualizado.listen(
      _aoAtualizarContato,
    );
  }

  SugestaoEscritaController? _criarSugestao() {
    if (!GetIt.instance.isRegistered<SugerirEscritaUsecase>()) return null;
    final guarda = _guarda;
    return SugestaoEscritaController(
      atendimentoId: widget.atendimentoId,
      campo: _inputController,
      obterUsecase: inject<ObterSugestaoEscritaUsecase>(),
      definirUsecase: inject<DefinirSugestaoEscritaUsecase>(),
      sugerirUsecase: inject<SugerirEscritaUsecase>(),
      avisoVisto: guarda?.read(chaveAvisoDeSugestao) == '1',
      aoEntenderAviso: () =>
          unawaited(guarda?.write(chaveAvisoDeSugestao, '1')),
    );
  }

  void _trocarModo(bool nota) {
    _sugestao?.aoTrocarModo(nota: nota);
    setState(() => _modoNota = nota);
  }

  void _aoDigitar() {
    _controller.avisarQueEstaDigitando();
    _sugestao?.aoDigitar();
  }

  Future<void> _definirSugestao({
    required bool ligada,
    required bool todas,
  }) async {
    final erro = await _sugestao?.definir(ligada: ligada, todas: todas);
    if (erro != null && mounted) _avisar(erro.message);
  }

  void _recarregarFicha() => _ficha.abrir(widget.atendimentoId);

  /// P6 — nunca com `forcar`: a foto quebrada se resolve com uma URL assinada
  /// nova, e a sincronização com o provedor é decisão do servidor.
  Future<void> _carregarContato() async {
    if (!GetIt.instance.isRegistered<ObterContatoUsecase>()) return;
    final res = await inject<ObterContatoUsecase>()(
      ObterContatoParameters(atendimentoId: widget.atendimentoId),
    );
    if (!mounted) return;
    if (res case Success(:final value)) setState(() => _contato = value);
  }

  /// O [AvatarDoContato] já avisa depois do quadro e uma vez por foto; aqui
  /// só se garante uma recarga por foto conhecida.
  void _fotoQuebrou() {
    if (_jaPediuFotoNova) return;
    _jaPediuFotoNova = true;
    unawaited(_carregarContato());
  }

  /// P6 — a foto do contato desta conversa mudou no storage, ou o cadastro dele
  /// mudou (F2, plano 47): busca o contato
  /// de novo para pegar a URL do objeto novo. Foto de outro contato não custa
  /// nada.
  void _aoAtualizarContato(int contatoId) {
    final daConversa = _contato?.contatoId ?? widget.noQuadro?.resumo.contatoId;
    if (daConversa == null || daConversa != contatoId) return;
    // Foto nova pode falhar de novo e merece o seu pedido de recarga.
    _jaPediuFotoNova = false;
    unawaited(_carregarContato());
  }

  @override
  void dispose() {
    unawaited(_contatoAtualizado?.cancel());
    _controller.close();
    _ficha.close();
    _detalhesProprios.dispose();
    // O painel seguinte pode já ter registrado o dele.
    if (widget.selecao?.cancelar == _cancelarSelecao) {
      widget.selecao?.cancelar = null;
    }
    unawaited(_sugestao?.close());
    _inputController.dispose();
    _rolagem.dispose();
    // P2b — solta o microfone e o recurso nativo; gravação em curso é
    // descartada junto com o arquivo temporário.
    unawaited(_gravador.dispose());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final conversa = BlocConsumer<ChatController, ViewState<ChatViewModel>>(
          bloc: _controller,
          // Chegou histórico ou mensagem nova: depois de desenhar, confere se o
          // fim está à vista.
          listenWhen: (_, atual) => atual is SuccessState<ChatViewModel>,
          listener: (_, atual) {
            if (atual is SuccessState<ChatViewModel>) {
              _atualizarDocumentos(atual.data.mensagens);
              _sugestao?.aoMudarConexao(
                conectado: switch (atual.data.connectionStatus) {
                  ChatConnectionStatus.reconectando ||
                  ChatConnectionStatus.caido => false,
                  _ => true,
                },
              );
            }
            WidgetsBinding.instance.addPostFrameCallback(
              (_) => _marcarSeNoFim(),
            );
          },
          builder: (context, state) {
            return switch (state) {
              InitialState() || LoadingState() => const Center(
                child: CircularProgressIndicator(),
              ),
              ErrorState(:final error) => AppErrorView(
                message: error.message,
                onRetry: () => _controller.abrir(widget.atendimentoId),
              ),
              // Voltar com mensagens escolhidas cancela a escolha, sem sair da
              // conversa.
              SuccessState(:final data) => PopScope(
                canPop: !_selecionando,
                onPopInvokedWithResult: (saiu, _) {
                  if (!saiu && _selecionando) _cancelarSelecao();
                },
                child: _ChatBody(
                  viewModel: data,
                  inputController: _inputController,
                  onEnviar: _enviar,
                  rolagem: _rolagem,
                  aoPararDeRolar: _marcarSeNoFim,
                  aoCitar: _controller.citar,
                  aoEncaminhar: _podeEncaminhar
                      ? (mensagem) => unawaited(_encaminhar([mensagem]))
                      : null,
                  aoSelecionar: _podeEncaminhar ? _alternarEscolha : null,
                  escolhidas: _selecionando ? _escolhidas.keys.toSet() : null,
                  aoCancelarSelecao: _cancelarSelecao,
                  aoEncaminharEscolhidas: () =>
                      unawaited(_encaminharEscolhidas()),
                  aoMidiaExpirada: _aoMidiaExpirada,
                  aoCancelarCitacao: _controller.cancelarCitacao,
                  aoDigitar: _aoDigitar,
                  sugestao: _sugestao,
                  aoDefinirSugestao: _definirSugestao,
                  corretor: _correcaoLigada ? _corretor : null,
                  aoAlternarCorrecao: _alternarCorrecao,
                  ortografia: _ortografia,
                  aoAnexar: _anexar,
                  aoGravar: _alternarGravacao,
                  aoColarComAtalho: _colarImagemDoAtalho,
                  aoColarImagem: _colarImagem,
                  gravando: _gravando,
                  modoNota: _modoNota,
                  aoTrocarModo: _trocarModo,
                ),
              ),
            };
          },
        );

        final contato = _contato;
        final resumo = widget.noQuadro?.resumo;
        final ficha = PainelFicha(
          contato: _contato,
          documentos: _documentos,
          aoMudarContato: () => unawaited(_carregarContato()),
          controller: _ficha,
          largura: null,
          noQuadro: widget.noQuadro,
          nomeDoContato: contato?.nomeParaExibir ?? '',
          telefoneDoContato: contato?.telefone ?? '',
          fotoDoContato: contato?.fotoUrl ?? '',
        );

        final cabecalho = widget.aoFechar == null
            ? null
            : _CabecalhoDoPainel(
                atendimentoId: widget.atendimentoId,
                nome:
                    contato?.nomeParaExibir ??
                    resumo?.nomeParaExibir ??
                    'Atendimento #${widget.atendimentoId}',
                telefone: contato?.telefone ?? resumo?.contatoTelefone ?? '',
                empresa: contato == null
                    ? resumo?.contatoEmpresa ?? ''
                    : contato.empresas.firstOrNull?.exibicao ?? '',
                fotoUrl: contato?.fotoUrl ?? resumo?.contatoFotoUrl ?? '',
                mostrarTelefone:
                    (contato?.nome.isNotEmpty ?? false) ||
                    (resumo?.contatoNome.isNotEmpty ?? false),
                noQuadro: widget.noQuadro,
                aoFalharFoto: _fotoQuebrou,
                aoFechar: widget.aoFechar!,
                detalhes: _detalhes,
                aoMinimizar: widget.aoMinimizar,
                aoExpandir: widget.aoExpandir,
              );
        // A faixa de ações fica fora da área que a gaveta cobre: com as
        // informações abertas por cima, Resolver e Nota continuam à mão.
        final acoes = _AcoesRapidas(
          noQuadro: widget.noQuadro,
          ficha: _ficha,
          aoAnotar: () => _trocarModo(true),
        );
        final corpo = conversa;
        Widget comCabecalho(Widget conteudo) => Column(
          children: [
            ?cabecalho,
            acoes,
            Expanded(child: conteudo),
          ],
        );

        // O painel de informações fica ao lado da conversa quando os dois
        // cabem. Numa largura menor (a conversa ao lado do quadro numa janela
        // média, o celular) ele vira gaveta sobre as mensagens, ABAIXO do
        // cabeçalho: minimizar, fechar e o próprio botão de detalhes continuam
        // à mão com ele aberto.
        // A partir daqui, conversa e informações dividem o painel meio a
        // meio; abaixo, cada metade ficaria estreita demais para ler.
        final cabemOsDois = constraints.maxWidth >= 640;
        return ValueListenableBuilder<bool>(
          valueListenable: _detalhes,
          builder: (context, abertos, _) {
            if (!abertos) return comCabecalho(corpo);
            if (cabemOsDois) {
              return Row(
                children: [
                  Expanded(child: comCabecalho(corpo)),
                  Expanded(child: ficha),
                ],
              );
            }
            return comCabecalho(
              Stack(
                children: [
                  Positioned.fill(child: corpo),
                  Positioned(
                    top: 0,
                    right: 0,
                    bottom: 0,
                    child: Material(
                      elevation: 12,
                      child: PainelFicha(
                        contato: _contato,
                        documentos: _documentos,
                        aoMudarContato: () => unawaited(_carregarContato()),
                        controller: _ficha,
                        noQuadro: widget.noQuadro,
                        nomeDoContato: contato?.nomeParaExibir ?? '',
                        telefoneDoContato: contato?.telefone ?? '',
                        fotoDoContato: contato?.fotoUrl ?? '',
                        largura: constraints.maxWidth < 380
                            ? constraints.maxWidth
                            : 380,
                        aoFechar: () => _detalhes.value = false,
                      ),
                    ),
                  ),
                ],
              ),
            );
          },
        );
      },
    );
  }

  /// B6 — a lista é invertida: o fim da conversa (a mensagem mais nova) é o
  /// início da rolagem. Perto dele, a pessoa está lendo o que chegou.
  ///
  /// P2 — e no outro extremo (o topo, que na lista invertida é o fim da
  /// extensão) está o histórico antigo: chegar lá pede a página anterior.
  void _marcarSeNoFim() {
    if (!mounted) return;
    final noFim = !_rolagem.hasClients || _rolagem.offset <= 48;
    if (noFim) _controller.marcarComoLida();
    if (_rolagem.hasClients &&
        _rolagem.offset >= _rolagem.position.maxScrollExtent - 200) {
      _controller.carregarAntigas();
    }
  }

  /// P3 — o gravador do áudio de voz. P2b — o `AudioRecorder` dentro dele só
  /// nasce no primeiro clique no microfone e é liberado no [dispose].
  late final GravadorDeAudio _gravador =
      widget.criarGravador?.call() ?? GravadorDeAudio();
  List<String> _documentos = const [];

  void _atualizarDocumentos(List<MensagemThread> mensagens) {
    final doCliente = mensagens
        .where((m) => m.remetente != 'atendente' && m.remetente != 'bot')
        .map((m) => m.conteudo);
    final novos = DocumentosDaConversa.extrair(doCliente);
    if (DocumentosDaConversa.mesmosDocumentos(novos, _documentos)) return;
    setState(() => _documentos = novos);
  }

  bool _gravando = false;

  /// Um clique de cada vez: entre o clique e o `start`/`stop` responder há
  /// espera nativa, e um segundo clique nesse meio embaralharia o estado.
  bool _mexendoNoGravador = false;

  /// P3 — escolhe um arquivo e o manda para a conversa.
  Future<void> _anexar() async {
    if (!GetIt.instance.isRegistered<EnviarMidiaUsecase>()) return;
    final escolha = await FilePicker.pickFiles(withData: true);
    final arquivo = escolha?.files.singleOrNull;
    if (arquivo == null) return;
    // No desktop o picker devolve `path`; na Web, `bytes`. O gateway espera
    // bytes, e ler o arquivo aqui evita espalhar essa diferença pela tela.
    final bytes = arquivo.bytes;
    if (bytes == null) return;
    await _enviarMidia(
      nomeArquivo: arquivo.name,
      mimetype: _mimetypePorExtensao(arquivo.extension),
      bytes: bytes,
    );
  }

  /// P3 — grava um áudio de voz e o envia no segundo clique.
  Future<void> _alternarGravacao() async {
    if (!GetIt.instance.isRegistered<EnviarMidiaUsecase>()) return;
    if (_mexendoNoGravador) return;
    _mexendoNoGravador = true;
    try {
      if (_gravando) {
        await _pararEEnviar();
      } else {
        await _iniciarGravacao();
      }
    } finally {
      _mexendoNoGravador = false;
    }
  }

  /// P2b — falha do microfone (sem dispositivo, ocupado, encoder ausente) vira
  /// aviso, e o botão continua pronto para outra tentativa.
  Future<void> _iniciarGravacao() async {
    try {
      if (!await _gravador.temPermissao()) {
        _avisar('Sem permissão para usar o microfone.');
        return;
      }
      await _gravador.iniciar();
    } catch (e) {
      developer.log(
        'falha ao iniciar gravação',
        name: 'operacional_module.audio',
        level: 900,
        error: e.runtimeType,
      );
      _avisar('Não deu para usar o microfone.');
      return;
    }
    if (!mounted) return;
    setState(() => _gravando = true);
    // Enquanto grava, o contato vê "gravando áudio...", como no WhatsApp.
    await _controller.avisarQueEstaDigitando(gravandoAudio: true);
  }

  Future<void> _pararEEnviar() async {
    FimDaGravacao fim;
    try {
      fim = await _gravador.parar();
    } catch (e) {
      developer.log(
        'falha ao concluir gravação',
        name: 'operacional_module.audio',
        level: 900,
        error: e.runtimeType,
      );
      fim = const GravacaoVazia();
      _avisar('Não deu para concluir a gravação.');
    }
    if (!mounted) return;
    setState(() => _gravando = false);
    await _controller.pararDeDigitar();
    switch (fim) {
      case GravacaoCurta():
        _avisar('Áudio curto demais: grave por pelo menos 1 segundo.');
      case GravacaoVazia():
        return;
      case AudioGravado(:final bytes):
        if (!mounted) return;
        await _enviarMidia(
          nomeArquivo: nomeDoAudioGravado,
          mimetype: mimetypeDoAudioGravado,
          bytes: bytes,
          ehPtt: true,
        );
    }
  }

  /// Só para quem pode escrever; sem os usecases (testes de tela) a conversa
  /// abre e apenas não oferece a ação.
  bool get _podeEncaminhar =>
      quadroPodeEscrever() &&
      GetIt.instance.isRegistered<EncaminharMensagensUsecase>() &&
      GetIt.instance.isRegistered<ListarDestinosEncaminhamentoUsecase>();

  void _cancelarSelecao() {
    widget.selecao?.cancelar = null;
    setState(() {
      _selecionando = false;
      _escolhidas.clear();
    });
  }

  /// Marca ou desmarca [mensagem]; a primeira abre o modo de seleção.
  void _alternarEscolha(MensagemThread mensagem) {
    // O compositor sai da tela na seleção: a gravação ficaria sem controle.
    if (_gravando) {
      _avisar('Termine a gravação do áudio antes de selecionar mensagens.');
      return;
    }
    if (_escolhidas.remove(mensagem.id) == null) {
      if (_escolhidas.length >= maximoDeMensagens) {
        _avisar('Selecione no máximo $maximoDeMensagens mensagens por vez.');
        return;
      }
      _escolhidas[mensagem.id] = mensagem;
    }
    widget.selecao?.cancelar = _cancelarSelecao;
    setState(() => _selecionando = true);
  }

  Future<void> _encaminharEscolhidas() async {
    if (_escolhidas.isEmpty) return;
    // Na ordem da conversa, não na da marcação.
    final mensagens = _escolhidas.values.toList()
      ..sort((a, b) {
        final porHora = a.timestamp.compareTo(b.timestamp);
        return porHora != 0 ? porHora : a.id.compareTo(b.id);
      });
    final algumAceito = await _encaminhar(mensagens);
    // Desistiu sem enviar nada: a escolha continua.
    if (mounted && algumAceito) _cancelarSelecao();
  }

  /// Abre o diálogo de destinos. Devolve `true` se algum destino aceitou.
  Future<bool> _encaminhar(List<MensagemThread> mensagens) async {
    final umaMidia = mensagens.length == 1 && mensagens.single.midia != null;
    // Guardados antes: a entrega é acompanhada mesmo depois de esta conversa
    // ser fechada.
    final messenger = ScaffoldMessenger.of(context);
    final navigator = Navigator.of(context);
    final abrir = widget.aoAbrirConversa;
    final eventos = inject<AtendimentoEventoStream>();

    void avisarFalha(int atendimentoId) {
      if (!messenger.mounted) return;
      messenger.showSnackBar(
        SnackBar(
          content: Text(
            umaMidia
                ? 'Não foi possível entregar a mídia a um atendimento.'
                : 'Uma mensagem encaminhada não foi entregue.',
          ),
          showCloseIcon: true,
          action: SnackBarAction(
            label: 'Abrir conversa',
            onPressed: () {
              if (abrir != null) {
                abrir(atendimentoId);
              } else if (navigator.mounted) {
                unawaited(
                  navigator.push(
                    MaterialPageRoute<void>(
                      builder: (_) => ChatPage(atendimentoId: atendimentoId),
                    ),
                  ),
                );
              }
            },
          ),
        ),
      );
    }

    final controller = EncaminhamentoController(
      mensagemIds: [for (final m in mensagens) m.id],
      listarUsecase: inject(),
      encaminharUsecase: inject(),
      aoAceitar: (List<ResultadoDoEncaminhamento> aceitos) =>
          VigiaDeEncaminhamento(
            eventos: eventos,
            aceitos: aceitos,
            aoFalhar: avisarFalha,
          ).iniciar(),
    );
    final concluido = await mostrarDialogoEncaminhar(
      context,
      mensagens: mensagens,
      controller: controller,
    );
    final total = controller.state.aceitos;
    unawaited(controller.close());
    if (concluido == true) {
      final oque = mensagens.length == 1
          ? ''
          : ' ${mensagens.length} mensagens';
      _avisar(
        'Encaminhando$oque para $total '
        '${total == 1 ? 'atendimento' : 'atendimentos'}',
      );
    }
    return total > 0;
  }

  void _avisar(String texto) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(texto)));
  }

  /// P3 — de onde vem a imagem colada; o plugin só é tocado no primeiro Ctrl+V.
  late final LeitorDeImagemColada _leitorDeImagem =
      widget.leitorDeImagem ?? LeitorDeImagemPasteboard();

  /// Um Ctrl+V de cada vez: segurar a tecla repete o evento, e cada repetição
  /// abriria outra prévia.
  bool _colandoImagem = false;

  /// P3 — Ctrl+V no campo. Roda em paralelo à colagem de texto do campo, que
  /// segue normalmente: aqui só se oferece a imagem quando a área de
  /// transferência não tem texto.
  ///
  /// Fora da Web: lá a leitura de imagem passa pelo `navigator.clipboard`,
  /// que pede permissão ao navegador — a cada Ctrl+V de texto, em alguns
  /// deles. Na Web a imagem entra pelo anexo.
  Future<void> _colarImagemDoAtalho() async {
    if (kIsWeb) return;
    await _colarImagem(doAtalho: true);
  }

  /// P3 — lê a imagem da área de transferência, mostra a prévia e envia pelo
  /// mesmo caminho do anexo. [doAtalho] distingue o Ctrl+V (silencioso quando
  /// não há imagem) do "Colar imagem" do menu (que avisa).
  Future<void> _colarImagem({bool doAtalho = false}) async {
    // Nota interna nunca vai ao contato: imagem não se oferece ali.
    if (_modoNota || _colandoImagem) return;
    if (!GetIt.instance.isRegistered<EnviarMidiaUsecase>()) return;
    _colandoImagem = true;
    try {
      if (doAtalho && await _leitorDeImagem.temTexto()) return;
      final imagem = await _leitorDeImagem.lerImagem();
      if (!mounted || _modoNota) return;
      if (imagem == null) {
        if (!doAtalho) _avisar('Não há imagem na área de transferência.');
        return;
      }
      final bytes = imagem.bytesPng;
      if (bytes.length > tetoDeImagemEmBytes) {
        final mb = (bytes.length / (1024 * 1024)).toStringAsFixed(1);
        _avisar(
          'Imagem grande demais para enviar ($mb MB). O limite é 5 MB — '
          'recorte a imagem ou envie como anexo compactado.',
        );
        return;
      }
      if (!await _confirmarEnvioDeImagem(bytes) || !mounted) return;
      await _enviarMidia(
        nomeArquivo: nomeDaImagemColada(DateTime.now()),
        mimetype: mimetypeDaImagemColada,
        bytes: bytes,
      );
    } finally {
      _colandoImagem = false;
    }
  }

  Future<bool> _confirmarEnvioDeImagem(Uint8List bytes) async {
    final confirmou = await showDialog<bool>(
      context: context,
      builder: (dialogo) => AlertDialog(
        title: const Text('Enviar imagem?'),
        content: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420, maxHeight: 320),
          child: Image.memory(
            bytes,
            fit: BoxFit.contain,
            // Prévia que não decodifica não impede o envio: o servidor confere
            // o conteúdo de novo.
            errorBuilder: (_, _, _) => const Padding(
              padding: EdgeInsets.all(AppSpacing.md),
              child: Text('Prévia indisponível.'),
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogo).pop(false),
            child: const Text('Cancelar'),
          ),
          FilledButton(
            // Como no WhatsApp: Ctrl+V abre a prévia e Enter envia.
            autofocus: true,
            onPressed: () => Navigator.of(dialogo).pop(true),
            child: const Text('Enviar'),
          ),
        ],
      ),
    );
    return confirmou == true;
  }

  Future<void> _enviarMidia({
    required String nomeArquivo,
    required String mimetype,
    required List<int> bytes,
    bool ehPtt = false,
  }) async {
    final res = await inject<EnviarMidiaUsecase>()(
      EnviarMidiaParameters(
        atendimentoId: widget.atendimentoId,
        nomeArquivo: nomeArquivo,
        mimetype: mimetype,
        bytes: bytes,
        // P2b — sem legenda: o servidor manda só a mídia, e o nome do
        // arquivo deixou de virar texto da mensagem.
        legenda: '',
        ehPtt: ehPtt,
      ),
    );
    if (!mounted) return;
    if (res case Failure(:final error)) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(error.message)));
      return;
    }
    // P1.1-A — recarga agendada, e não `abrir()`: abrir troca a conversa
    // inteira pelo spinner de tela cheia só para mostrar uma bolha nova.
    _controller.recarregar(motivo: 'envio_midia');
  }

  /// O servidor decide o que aceita pelo mimetype; o picker devolve só a
  /// extensão. Desconhecido vai como binário, e o servidor recusa se não puder.
  static String _mimetypePorExtensao(String? extensao) => switch (extensao
      ?.toLowerCase()) {
    'jpg' || 'jpeg' => 'image/jpeg',
    'png' => 'image/png',
    'gif' => 'image/gif',
    'webp' => 'image/webp',
    'pdf' => 'application/pdf',
    'mp3' => 'audio/mpeg',
    'ogg' => 'audio/ogg',
    'm4a' => 'audio/mp4',
    'mp4' => 'video/mp4',
    'doc' => 'application/msword',
    'docx' =>
      'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    'xls' => 'application/vnd.ms-excel',
    'xlsx' =>
      'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
    _ => 'application/octet-stream',
  };

  Future<void> _enviar() async {
    final texto = _inputController.text.trim();
    if (texto.isEmpty) return;
    // O envio nunca espera a sugestão: a pendente é descartada.
    _sugestao?.parar();
    // Aba "Nota interna": vai para a ficha, nunca para o contato.
    if (_modoNota) {
      final messenger = ScaffoldMessenger.of(context);
      final falha = await _ficha.anotar(texto);
      if (falha != null) {
        messenger.showSnackBar(SnackBar(content: Text(falha.message)));
        return;
      }
      _inputController.clear();
      messenger.showSnackBar(
        const SnackBar(content: Text('Nota interna salva.')),
      );
      return;
    }
    _inputController.clear();
    final erro = await _controller.enviar(texto);
    if (erro != null && mounted) {
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(erro.message)));
    }
  }
}

/// A conversa como tela inteira — o caminho do celular e da janela estreita,
/// onde não há espaço para quadro e conversa lado a lado.
///
/// Em janela larga o quadro embute [PainelDeConversa] diretamente e esta
/// página não entra em cena.
class ChatPage extends StatefulWidget {
  final int atendimentoId;

  const ChatPage({super.key, required this.atendimentoId});

  @override
  State<ChatPage> createState() => _ChatPageState();
}

class _ChatPageState extends State<ChatPage> {
  /// O painel de informações: ao lado da conversa quando cabe (e aí já abre
  /// à vista), gaveta aberta pelo botão da barra do topo quando não cabe.
  ValueNotifier<bool>? _detalhes;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _detalhes ??= ValueNotifier<bool>(
      MediaQuery.sizeOf(context).width >=
          larguraDaConversa + larguraDasInformacoes,
    );
  }

  @override
  void dispose() {
    _detalhes?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final detalhes = _detalhes!;
    return AppScaffold(
      title: 'Atendimento #${widget.atendimentoId}',
      actions: [
        ValueListenableBuilder<bool>(
          valueListenable: detalhes,
          builder: (context, abertos, _) => IconButton(
            icon: Icon(abertos ? Icons.info : Icons.info_outline),
            tooltip: 'Detalhes do atendimento',
            onPressed: () => detalhes.value = !abertos,
          ),
        ),
      ],
      body: PainelDeConversa(
        atendimentoId: widget.atendimentoId,
        detalhesAbertos: detalhes,
      ),
    );
  }
}

/// O topo da conversa embutida (`ws-chat__head`): com quem é, em que etapa e
/// com quem está, e os controles de foco.
///
/// Só aparece embutido. Como tela cheia quem cumpre esse papel é a `AppBar`,
/// com o botão de voltar que o sistema já desenha — dois cabeçalhos seriam um
/// a mais.
class _CabecalhoDoPainel extends StatelessWidget {
  final int atendimentoId;
  final String nome;
  final String telefone;

  /// F2 (plano 47) — a empresa principal; vazia sem vínculo.
  final String empresa;
  final String fotoUrl;

  /// O telefone só vai para a linha de baixo quando o nome não é ele mesmo.
  final bool mostrarTelefone;
  final AtendimentoNoQuadro? noQuadro;
  final VoidCallback aoFalharFoto;
  final VoidCallback aoFechar;
  final ValueNotifier<bool> detalhes;
  final VoidCallback? aoMinimizar;
  final VoidCallback? aoExpandir;

  const _CabecalhoDoPainel({
    required this.atendimentoId,
    required this.nome,
    required this.telefone,
    required this.empresa,
    required this.fotoUrl,
    required this.mostrarTelefone,
    required this.noQuadro,
    required this.aoFalharFoto,
    required this.aoFechar,
    required this.detalhes,
    this.aoMinimizar,
    this.aoExpandir,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final resumo = noQuadro?.resumo;
    final estiloDaLinha = TextStyle(fontSize: 11, color: colors.fgMuted);
    final partes = <Widget>[
      if (empresa.isNotEmpty) Text(empresa, style: estiloDaLinha),
      if (mostrarTelefone && telefone.isNotEmpty)
        Text(telefone, style: estiloDaLinha),
      if (noQuadro case final q? when q.etapaNome.isNotEmpty)
        Text(q.etapaNome, style: estiloDaLinha),
      if (resumo != null && resumo.atendenteNome.isNotEmpty)
        Text('com ${resumo.atendenteNome}', style: estiloDaLinha),
    ];

    return Container(
      padding: const EdgeInsets.fromLTRB(8, 10, 8, 10),
      decoration: BoxDecoration(
        color: colors.card,
        border: Border(bottom: BorderSide(color: colors.border)),
      ),
      child: Row(
        children: [
          if (aoMinimizar != null)
            _BotaoDoCabecalho(
              icone: Icons.keyboard_double_arrow_right,
              dica: 'Minimizar (Esc)',
              aoTocar: aoMinimizar!,
            ),
          const SizedBox(width: 4),
          AvatarDoContato(
            nome: nome,
            fotoUrl: fotoUrl,
            raio: 19,
            aoFalharFoto: aoFalharFoto,
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  nome,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: 14,
                    fontWeight: FontWeight.w600,
                    height: 1.2,
                    color: colors.fgStrong,
                  ),
                ),
                if (partes.isNotEmpty) ...[
                  const SizedBox(height: 1),
                  Wrap(
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: 6,
                    children: [
                      for (var i = 0; i < partes.length; i++) ...[
                        if (i > 0)
                          Container(
                            width: 3,
                            height: 3,
                            decoration: BoxDecoration(
                              color: colors.fgSubtle,
                              shape: BoxShape.circle,
                            ),
                          ),
                        partes[i],
                      ],
                    ],
                  ),
                ],
              ],
            ),
          ),
          if (aoExpandir != null)
            _BotaoDoCabecalho(
              icone: Icons.open_in_full,
              dica: 'Expandir (Alt+3)',
              aoTocar: aoExpandir!,
            ),
          ValueListenableBuilder<bool>(
            valueListenable: detalhes,
            builder: (context, abertos, _) => _BotaoDoCabecalho(
              icone: abertos ? Icons.info : Icons.info_outline,
              dica: 'Detalhes do atendimento (i)',
              ativo: abertos,
              aoTocar: () => detalhes.value = !abertos,
            ),
          ),
          _BotaoDoCabecalho(
            icone: Icons.close,
            dica: 'Fechar a conversa',
            aoTocar: aoFechar,
          ),
        ],
      ),
    );
  }
}

/// Botão quadrado de ícone do cabeçalho (`ws-chat__iconbtn`).
class _BotaoDoCabecalho extends StatelessWidget {
  final IconData icone;
  final String dica;
  final VoidCallback aoTocar;
  final bool ativo;

  const _BotaoDoCabecalho({
    required this.icone,
    required this.dica,
    required this.aoTocar,
    this.ativo = false,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return IconButton(
      icon: Icon(icone, size: 18),
      tooltip: dica,
      color: ativo ? colors.accent : colors.fgMuted,
      style: IconButton.styleFrom(
        minimumSize: const Size(32, 32),
        shape: const RoundedRectangleBorder(borderRadius: AppRadius.md),
      ),
      onPressed: aoTocar,
    );
  }
}

/// A faixa de ações rápidas sob o cabeçalho (`ws-chat__qstrip`): transferir,
/// pendência, resolver, nota, etiqueta e cancelar — o que se faz o dia
/// inteiro, a um clique, sem sair da conversa.
class _AcoesRapidas extends StatelessWidget {
  final AtendimentoNoQuadro? noQuadro;
  final FichaController ficha;

  /// "Nota" leva o compositor para a aba de nota interna.
  final VoidCallback aoAnotar;

  const _AcoesRapidas({
    required this.noQuadro,
    required this.ficha,
    required this.aoAnotar,
  });

  Future<void> _rodar(
    BuildContext context,
    Future<String?> Function() acao,
  ) async {
    final messenger = ScaffoldMessenger.of(context);
    final erro = await acao();
    if (erro != null) {
      messenger.showSnackBar(SnackBar(content: Text(erro)));
    }
  }

  Future<void> _cancelar(BuildContext context, AtendimentoNoQuadro q) async {
    final confirmou = await showDialog<bool>(
      context: context,
      builder: (dialogo) => AlertDialog(
        title: const Text('Cancelar o atendimento?'),
        content: const Text(
          'A conversa sai da fila de trabalho. Se o contato escrever de novo, '
          'um atendimento novo começa.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(dialogo).pop(false),
            child: const Text('Voltar'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogo).pop(true),
            child: const Text('Cancelar atendimento'),
          ),
        ],
      ),
    );
    if (confirmou != true || !context.mounted) return;
    await _rodar(context, () => q.definirStatus('cancelado'));
  }

  @override
  Widget build(BuildContext context) {
    if (!quadroPodeEscrever()) return const SizedBox.shrink();
    final colors = context.colors;
    final q = noQuadro;
    final status = q?.resumo.status ?? '';

    final botoes = <Widget>[
      if (q != null && q.outrosFluxos.isNotEmpty)
        PopupMenuButton<int>(
          tooltip: 'Transferir para outro quadro',
          onSelected: (id) => _rodar(context, () => q.transferirParaFluxo(id)),
          itemBuilder: (_) => [
            for (final f in q.outrosFluxos)
              PopupMenuItem(
                value: f.id,
                child: Text('Transferir para ${f.rotulo}'),
              ),
          ],
          child: const BotaoDeAcao(
            rotulo: 'Transferir',
            icone: Icons.swap_horiz,
            tom: TomDaAcao.ouro,
            aoTocar: null,
          ),
        ),
      if (q != null && q.resumo.atendenteHumanoId == null)
        BotaoDeAcao(
          rotulo: 'Assumir',
          icone: Icons.person_add_alt_1_outlined,
          tom: TomDaAcao.ouro,
          aoTocar: () => _rodar(context, () => q.assumir(true)),
        ),
      if (q != null && status != 'pendencia')
        BotaoDeAcao(
          rotulo: 'Pendência',
          icone: Icons.schedule,
          aoTocar: () => _rodar(context, () => q.definirStatus('pendencia')),
        ),
      if (q != null && status != 'resolvido')
        BotaoDeAcao(
          rotulo: 'Resolver',
          icone: Icons.check,
          tom: TomDaAcao.sucesso,
          aoTocar: () => _rodar(context, () => q.definirStatus('resolvido')),
        ),
      BotaoDeAcao(
        rotulo: 'Nota',
        icone: Icons.sticky_note_2_outlined,
        aoTocar: aoAnotar,
      ),
      BlocBuilder<FichaController, ViewState<FichaAtendimento>>(
        bloc: ficha,
        builder: (context, state) {
          final disponiveis = switch (state) {
            SuccessState(:final data) => data.disponiveis,
            _ => const <Etiqueta>[],
          };
          return PopupMenuButton<int>(
            tooltip: 'Etiquetar a conversa',
            onSelected: (id) => id < 0
                ? abrirDialogoDeEtiqueta(context, ficha)
                : alternarEtiqueta(context, ficha, id, aplicar: true),
            itemBuilder: (_) => [
              for (final e in disponiveis)
                PopupMenuItem(
                  value: e.id,
                  child: Row(
                    children: [
                      CircleAvatar(
                        radius: 5,
                        backgroundColor: corDaEtiqueta(e.cor),
                      ),
                      const SizedBox(width: 8),
                      Text(e.nome),
                    ],
                  ),
                ),
              if (disponiveis.isNotEmpty) const PopupMenuDivider(),
              const PopupMenuItem(value: -1, child: Text('Nova etiqueta…')),
            ],
            child: const BotaoDeAcao(
              rotulo: 'Etiqueta',
              icone: Icons.sell_outlined,
              aoTocar: null,
            ),
          );
        },
      ),
      if (q != null && status != 'cancelado')
        BotaoDeAcao(
          rotulo: 'Cancelar',
          icone: Icons.block,
          tom: TomDaAcao.perigo,
          aoTocar: () => _cancelar(context, q),
        ),
    ];

    return Container(
      width: double.infinity,
      decoration: BoxDecoration(
        color: colors.card,
        border: Border(bottom: BorderSide(color: colors.border)),
      ),
      // Quebra linha em vez de rolar: na conversa de 460px ao lado do quadro,
      // a rolagem escondia "Resolver" e "Cancelar" fora da vista.
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
      child: Wrap(spacing: 6, runSpacing: 6, children: botoes),
    );
  }
}

class _ChatBody extends StatelessWidget {
  final ChatViewModel viewModel;
  final TextEditingController inputController;
  final VoidCallback onEnviar;
  final ScrollController rolagem;
  final VoidCallback aoPararDeRolar;
  final void Function(MensagemThread) aoCitar;

  /// `null` esconde a ação (só leitura).
  final void Function(MensagemThread)? aoEncaminhar;

  /// Marca ou desmarca a mensagem para encaminhar; `null` esconde a ação.
  final void Function(MensagemThread)? aoSelecionar;

  /// Ids marcados; `null` = fora do modo de seleção.
  final Set<int>? escolhidas;
  final VoidCallback aoCancelarSelecao;
  final VoidCallback aoEncaminharEscolhidas;

  /// P2a — o anexo de uma bolha não carregou.
  final void Function(MensagemThread) aoMidiaExpirada;
  final VoidCallback aoCancelarCitacao;
  final VoidCallback aoDigitar;
  final VoidCallback aoAnexar;
  final VoidCallback aoGravar;

  /// P3 — Ctrl+V no campo e "Colar imagem" do menu de contexto.
  final VoidCallback aoColarComAtalho;
  final VoidCallback aoColarImagem;
  final bool gravando;
  final bool modoNota;
  final ValueChanged<bool> aoTrocarModo;
  final SugestaoEscritaController? sugestao;
  final void Function({required bool ligada, required bool todas})
  aoDefinirSugestao;

  /// Nulo = correção automática desligada.
  final CorretorAoDigitar? corretor;
  final VoidCallback aoAlternarCorrecao;

  /// Nula fora do app Windows.
  final OrtografiaDoCampo? ortografia;

  const _ChatBody({
    required this.viewModel,
    required this.inputController,
    required this.onEnviar,
    required this.rolagem,
    required this.aoPararDeRolar,
    required this.aoCitar,
    required this.aoEncaminhar,
    required this.aoSelecionar,
    required this.escolhidas,
    required this.aoCancelarSelecao,
    required this.aoEncaminharEscolhidas,
    required this.aoMidiaExpirada,
    required this.aoCancelarCitacao,
    required this.aoDigitar,
    required this.aoAnexar,
    required this.aoGravar,
    required this.aoColarComAtalho,
    required this.aoColarImagem,
    required this.gravando,
    required this.modoNota,
    required this.aoTrocarModo,
    required this.sugestao,
    required this.aoDefinirSugestao,
    required this.corretor,
    required this.aoAlternarCorrecao,
    required this.ortografia,
  });

  @override
  Widget build(BuildContext context) {
    final escuro = Theme.of(context).brightness == Brightness.dark;
    // P1 — índice de cada bolha pelo id, para o `findChildIndexCallback`
    // não varrer a lista a cada item.
    final posicaoPorId = <int, int>{
      for (var i = 0; i < viewModel.mensagens.length; i++)
        viewModel.mensagens[i].id: i,
    };
    return Column(
      children: [
        ChatConnectionBadge(status: viewModel.connectionStatus),
        if (viewModel.presencaDoContato.isNotEmpty)
          _AvisoDePresenca(situacao: viewModel.presencaDoContato),
        Expanded(
          child: ColoredBox(
            // O fundo bege do WhatsApp (`--ws-chat-bg`): é onde quem atende
            // já está acostumado a ler conversa.
            color: (escuro ? AppColors.dark : AppColors.light).chatBg,
            child: viewModel.mensagens.isEmpty
                ? const AppEmptyView(
                    icon: Icons.chat_bubble_outline,
                    title: 'Nenhuma mensagem ainda',
                    subtitle:
                        'Envie a primeira mensagem para iniciar a conversa.',
                  )
                : NotificationListener<ScrollEndNotification>(
                    onNotification: (_) {
                      aoPararDeRolar();
                      return false;
                    },
                    child: ListView.builder(
                      controller: rolagem,
                      reverse: true,
                      padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
                      // O item extra é o topo da rolagem: spinner enquanto o
                      // histórico antigo vem, ou nada quando acabou.
                      itemCount: viewModel.mensagens.length + 1,
                      // P1 — com a `key` por id, a bolha acompanha a mensagem
                      // quando a lista muda (chega uma nova embaixo, entra o
                      // histórico em cima) em vez de herdar o estado da
                      // vizinha. Sem este callback o `ListView` ignora as
                      // chaves e casa os itens só pela posição.
                      findChildIndexCallback: (key) {
                        if (key is! ValueKey<int>) return null;
                        final posicao = posicaoPorId[key.value];
                        return posicao == null
                            ? null
                            : viewModel.mensagens.length - 1 - posicao;
                      },
                      itemBuilder: (context, index) {
                        if (index == viewModel.mensagens.length) {
                          return viewModel.carregandoAntigas
                              ? const Padding(
                                  padding: EdgeInsets.all(AppSpacing.md),
                                  child: Center(
                                    child: SizedBox(
                                      height: 18,
                                      width: 18,
                                      child: CircularProgressIndicator(
                                        strokeWidth: 2,
                                      ),
                                    ),
                                  ),
                                )
                              : const SizedBox.shrink();
                        }
                        final posicao = viewModel.mensagens.length - 1 - index;
                        final mensagem = viewModel.mensagens[posicao];
                        final anterior = posicao == 0
                            ? null
                            : viewModel.mensagens[posicao - 1];
                        // P1.1-D — a vizinha de baixo (mais nova). Com a
                        // anterior, decide se a bolha abre, continua ou
                        // fecha o bloco do mesmo remetente.
                        final proxima =
                            posicao == viewModel.mensagens.length - 1
                            ? null
                            : viewModel.mensagens[posicao + 1];
                        return Column(
                          // P1 — o id é a identidade que existe no cliente: a
                          // pendente local não carrega o `action_id` da fila, e
                          // a remota não o devolve. Na promoção (id negativo →
                          // id do servidor) a chave muda e a bolha é refeita,
                          // mas na mesma posição — a pendente já está no fim
                          // (`ordenarParaExibir`), então não há salto.
                          key: ValueKey<int>(mensagem.id),
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            if (mudouODia(anterior, mensagem))
                              _SeparadorDeDia(dia: mensagem.timestamp),
                            _LinhaSelecionavel(
                              mensagem: mensagem,
                              escolhidas: escolhidas,
                              aoAlternar: aoSelecionar,
                              child: ChatMessageBubble(
                                mensagem: mensagem,
                                aoCitar: () => aoCitar(mensagem),
                                aoEncaminhar: aoEncaminhar == null
                                    ? null
                                    : () => aoEncaminhar!(mensagem),
                                aoSelecionar: aoSelecionar == null
                                    ? null
                                    : () => aoSelecionar!(mensagem),
                                aoMidiaExpirada: () =>
                                    aoMidiaExpirada(mensagem),
                                // O separador de dia sempre quebra o bloco:
                                // `mesmoBloco` exige o mesmo dia.
                                posicao: posicaoNoGrupo(
                                  anterior,
                                  mensagem,
                                  proxima,
                                ),
                              ),
                            ),
                          ],
                        );
                      },
                    ),
                  ),
          ),
        ),
        if (viewModel.citando case final citada? when escolhidas == null)
          _BarraDeCitacao(mensagem: citada, aoCancelar: aoCancelarCitacao),
        // P16 — quem só lê vê a conversa inteira, sem a caixa de envio que o
        // servidor recusaria.
        if (!quadroPodeEscrever())
          const Padding(
            padding: EdgeInsets.all(AppSpacing.md),
            child: Text(
              'Você tem acesso só de leitura a esta conversa.',
              textAlign: TextAlign.center,
            ),
          )
        else if (escolhidas case final marcadas?)
          _BarraDeSelecao(
            quantas: marcadas.length,
            aoCancelar: aoCancelarSelecao,
            aoEncaminhar: aoEncaminharEscolhidas,
          )
        else
          _Compositor(
            inputController: inputController,
            onEnviar: onEnviar,
            aoDigitar: aoDigitar,
            aoAnexar: aoAnexar,
            aoGravar: aoGravar,
            aoColarComAtalho: aoColarComAtalho,
            aoColarImagem: aoColarImagem,
            gravando: gravando,
            modoNota: modoNota,
            aoTrocarModo: aoTrocarModo,
            sugestao: sugestao,
            aoDefinirSugestao: aoDefinirSugestao,
            corretor: corretor,
            aoAlternarCorrecao: aoAlternarCorrecao,
            ortografia: ortografia,
          ),
      ],
    );
  }
}

/// A bolha com a caixa de marcar à esquerda, no modo de seleção.
///
/// Ali o clique em qualquer ponto da linha marca, e a bolha não responde: tocar
/// num áudio ou abrir uma imagem sem querer atrapalharia a escolha. A estrutura
/// é a mesma fora do modo, para a bolha não perder o estado ao entrar nele.
class _LinhaSelecionavel extends StatelessWidget {
  final MensagemThread mensagem;

  /// `null` = fora do modo de seleção.
  final Set<int>? escolhidas;
  final void Function(MensagemThread)? aoAlternar;
  final Widget child;

  const _LinhaSelecionavel({
    required this.mensagem,
    required this.escolhidas,
    required this.aoAlternar,
    required this.child,
  });

  @override
  Widget build(BuildContext context) {
    final ativo = escolhidas != null;
    final marcada = escolhidas?.contains(mensagem.id) ?? false;
    final alternar = ativo && mensagem.podeEncaminhar && aoAlternar != null
        ? () => aoAlternar!(mensagem)
        : null;
    return GestureDetector(
      behavior: ativo ? HitTestBehavior.opaque : HitTestBehavior.deferToChild,
      onTap: alternar,
      child: ColoredBox(
        color: marcada ? context.colors.accentSoft : Colors.transparent,
        child: Row(
          children: [
            if (ativo)
              Checkbox(
                key: ValueKey('escolher-${mensagem.id}'),
                value: marcada,
                semanticLabel: 'Selecionar mensagem',
                onChanged: alternar == null ? null : (_) => alternar(),
              ),
            Expanded(
              key: const ValueKey('bolha'),
              child: IgnorePointer(
                ignoring: ativo,
                child: Opacity(
                  // O que não pode ser encaminhado (figurinha, arquivo que
                  // expirou) fica apagado.
                  opacity: ativo && alternar == null ? 0.5 : 1,
                  child: child,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// No lugar do compositor enquanto se escolhem mensagens.
class _BarraDeSelecao extends StatelessWidget {
  final int quantas;
  final VoidCallback aoCancelar;
  final VoidCallback aoEncaminhar;

  const _BarraDeSelecao({
    required this.quantas,
    required this.aoCancelar,
    required this.aoEncaminhar,
  });

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.all(AppSpacing.sm),
      child: Row(
        children: [
          IconButton(
            icon: const Icon(Icons.close),
            tooltip: 'Cancelar seleção',
            onPressed: aoCancelar,
          ),
          const SizedBox(width: AppSpacing.sm),
          Expanded(
            child: Text(
              quantas == 1 ? '1 selecionada' : '$quantas selecionadas',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          PrimaryButton(
            label: 'Encaminhar',
            icon: Icons.shortcut,
            expand: false,
            onPressed: quantas == 0 ? null : aoEncaminhar,
          ),
        ],
      ),
    );
  }
}

/// A caixa de envio (`ws-composer`), com as abas "Mensagem" e "Nota interna".
///
/// A nota interna sai pelo mesmo lugar em que se escreve a mensagem — e por
/// isso a caixa muda de cor: mandar ao cliente o que era para a equipe é o
/// erro que ela existe para evitar.
class _Compositor extends StatelessWidget {
  final TextEditingController inputController;
  final VoidCallback onEnviar;
  final VoidCallback aoDigitar;
  final VoidCallback aoAnexar;
  final VoidCallback aoGravar;
  final VoidCallback aoColarComAtalho;
  final VoidCallback aoColarImagem;
  final bool gravando;
  final bool modoNota;
  final ValueChanged<bool> aoTrocarModo;
  final SugestaoEscritaController? sugestao;
  final void Function({required bool ligada, required bool todas})
  aoDefinirSugestao;

  /// Nulo = correção automática desligada.
  final CorretorAoDigitar? corretor;
  final VoidCallback aoAlternarCorrecao;

  /// Nula fora do app Windows.
  final OrtografiaDoCampo? ortografia;

  const _Compositor({
    required this.inputController,
    required this.onEnviar,
    required this.aoDigitar,
    required this.aoAnexar,
    required this.aoGravar,
    required this.aoColarComAtalho,
    required this.aoColarImagem,
    required this.gravando,
    required this.modoNota,
    required this.aoTrocarModo,
    required this.sugestao,
    required this.aoDefinirSugestao,
    required this.corretor,
    required this.aoAlternarCorrecao,
    required this.ortografia,
  });

  /// P3 — Ctrl+V (Cmd+V no macOS) no campo. NÃO consome o atalho: o evento
  /// segue para o `Shortcuts` do app e a colagem de texto do `EditableText`
  /// acontece como sempre; em paralelo, a tela oferece a imagem se houver.
  /// Sobrescrever o `PasteTextIntent` num ancestral não funcionaria — o
  /// `EditableText` registra as próprias `Actions`.
  KeyEventResult _aoTecla(FocusNode _, KeyEvent evento) {
    final teclado = HardwareKeyboard.instance;
    final colar =
        evento is KeyDownEvent &&
        evento.logicalKey == LogicalKeyboardKey.keyV &&
        (teclado.isControlPressed || teclado.isMetaPressed);
    if (colar && !modoNota) aoColarComAtalho();
    // Consumido só com sugestão pronta: fora dela o atalho é de quem o quiser.
    if (evento is KeyDownEvent &&
        evento.logicalKey == LogicalKeyboardKey.space &&
        teclado.isControlPressed &&
        sugestao?.state.fase == FaseDaSugestao.pronta) {
      sugestao!.usar();
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  /// O que a sugestão desenha se redesenha sozinho: a conversa inteira não
  /// precisa acompanhar cada pausa de digitação.
  ///
  /// Sem o recurso, bloqueado ou em nota interna, o estado vem nulo.
  Widget _comSugestao(Widget Function(SugestaoEscritaEstado?) desenhar) {
    final controller = sugestao;
    if (controller == null || modoNota) return desenhar(null);
    return BlocBuilder<SugestaoEscritaController, SugestaoEscritaEstado>(
      bloc: controller,
      builder: (_, estado) => desenhar(estado.disponivel ? estado : null),
    );
  }

  /// P3 — o menu de contexto do campo ganha "Colar imagem" (fora da nota).
  Widget _menuDeContexto(BuildContext context, EditableTextState campo) {
    return AdaptiveTextSelectionToolbar.buttonItems(
      anchors: campo.contextMenuAnchors,
      buttonItems: [
        ...?ortografia?.itensDoMenu(campo),
        ...campo.contextMenuButtonItems,
        if (!modoNota)
          ContextMenuButtonItem(
            label: 'Colar imagem',
            onPressed: () {
              campo.hideToolbar();
              aoColarImagem();
            },
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final escuro = Theme.of(context).brightness == Brightness.dark;
    return Container(
      decoration: BoxDecoration(
        color: escuro ? colors.panel : context.colors.chatFoot,
        border: Border(top: BorderSide(color: colors.border)),
      ),
      padding: const EdgeInsets.fromLTRB(12, 4, 12, 8),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _comSugestao(
            (estado) => estado == null
                ? const SizedBox.shrink()
                : BarraDeSugestao(
                    estado: estado,
                    aoUsar: sugestao!.usar,
                    aoDispensar: sugestao!.dispensar,
                    aoDesfazer: sugestao!.desfazer,
                    aoEntenderAviso: sugestao!.entenderAviso,
                    aoDesligar: () =>
                        aoDefinirSugestao(ligada: false, todas: true),
                  ),
          ),
          // Em janela estreita, com a ficha aberta, o controle não cabe ao lado
          // das abas: desce para a linha de baixo.
          SizedBox(
            width: double.infinity,
            child: Wrap(
              alignment: WrapAlignment.spaceBetween,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _Aba(
                      rotulo: 'Mensagem',
                      icone: Icons.chat_outlined,
                      ativa: !modoNota,
                      aoTocar: () => aoTrocarModo(false),
                    ),
                    _Aba(
                      rotulo: 'Nota interna',
                      icone: Icons.lock_outline,
                      ativa: modoNota,
                      aoTocar: () => aoTrocarModo(true),
                    ),
                  ],
                ),
                _comSugestao(
                  (estado) => ControleDeSugestao(
                    estado: estado,
                    aoDefinir: aoDefinirSugestao,
                    correcaoLigada: corretor != null,
                    aoAlternarCorrecao: aoAlternarCorrecao,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 4),
          Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              if (!modoNota) ...[
                _BotaoRedondoDoCompositor(
                  icone: Icons.attach_file,
                  dica: 'Anexar arquivo',
                  aoTocar: aoAnexar,
                ),
                _BotaoRedondoDoCompositor(
                  icone: gravando ? Icons.stop_circle : Icons.mic_none,
                  dica: gravando ? 'Parar e enviar' : 'Gravar áudio',
                  cor: gravando ? colors.danger : null,
                  aoTocar: aoGravar,
                ),
                const SizedBox(width: 4),
              ],
              Expanded(
                child: Focus(
                  // Só escuta: o foco continua no campo de texto.
                  canRequestFocus: false,
                  skipTraversal: true,
                  onKeyEvent: _aoTecla,
                  child: Listener(
                    onPointerDown: ortografia?.aoApertar,
                    child: TextField(
                      controller: inputController,
                      spellCheckConfiguration: ortografia?.configuracao,
                      contextMenuBuilder: _menuDeContexto,
                      minLines: 1,
                      maxLines: 5,
                      textInputAction: TextInputAction.send,
                      inputFormatters: [?corretor],
                      onChanged: (_) {
                        if (!modoNota) aoDigitar();
                      },
                      onSubmitted: (_) => onEnviar(),
                      style: TextStyle(fontSize: 13, color: colors.fgStrong),
                      decoration: InputDecoration(
                        isDense: true,
                        hintText: modoNota
                            ? 'Nota interna — só a equipe vê'
                            : 'Digite uma mensagem…',
                        filled: true,
                        fillColor: modoNota
                            ? colors.warningSoft
                            : colors.inputBg,
                        contentPadding: const EdgeInsets.symmetric(
                          horizontal: 14,
                          vertical: 10,
                        ),
                        border: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(22),
                          borderSide: BorderSide(color: colors.border),
                        ),
                        enabledBorder: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(22),
                          borderSide: BorderSide(
                            color: modoNota ? colors.warning : colors.border,
                          ),
                        ),
                        focusedBorder: OutlineInputBorder(
                          borderRadius: BorderRadius.circular(22),
                          borderSide: BorderSide(
                            color: modoNota ? colors.warning : colors.accent,
                            width: 1.5,
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              IconButton.filled(
                onPressed: onEnviar,
                tooltip: modoNota ? 'Salvar nota interna' : 'Enviar mensagem',
                style: IconButton.styleFrom(
                  backgroundColor: modoNota ? colors.warning : colors.success,
                  foregroundColor: Colors.white,
                  minimumSize: const Size(38, 38),
                ),
                icon: Icon(modoNota ? Icons.lock : Icons.send, size: 18),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _Aba extends StatelessWidget {
  final String rotulo;
  final IconData icone;
  final bool ativa;
  final VoidCallback aoTocar;

  const _Aba({
    required this.rotulo,
    required this.icone,
    required this.ativa,
    required this.aoTocar,
  });

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final cor = ativa ? colors.accentHover : colors.fgMuted;
    return InkWell(
      onTap: aoTocar,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
        decoration: BoxDecoration(
          border: Border(
            bottom: BorderSide(
              color: ativa ? colors.accent : Colors.transparent,
              width: 2,
            ),
          ),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icone, size: 13, color: cor),
            const SizedBox(width: 5),
            Text(
              rotulo,
              style: TextStyle(
                fontSize: 11.5,
                fontWeight: ativa ? FontWeight.w600 : FontWeight.w500,
                color: cor,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _BotaoRedondoDoCompositor extends StatelessWidget {
  final IconData icone;
  final String dica;
  final VoidCallback aoTocar;
  final Color? cor;

  const _BotaoRedondoDoCompositor({
    required this.icone,
    required this.dica,
    required this.aoTocar,
    this.cor,
  });

  @override
  Widget build(BuildContext context) {
    return IconButton(
      icon: Icon(icone, size: 20),
      tooltip: dica,
      color: cor ?? context.colors.fgMuted,
      onPressed: aoTocar,
    );
  }
}

/// P2 — a conversa separa os dias, como o WhatsApp: sem isso, uma resposta de
/// ontem e uma de hoje ficam coladas e a pessoa lê fora de contexto.
bool mudouODia(MensagemThread? anterior, MensagemThread atual) {
  if (anterior == null) return true;
  final a = anterior.timestamp;
  final b = atual.timestamp;
  return a.year != b.year || a.month != b.month || a.day != b.day;
}

/// A etiqueta de data entre as bolhas ("Hoje", "Ontem" ou a data).
class _SeparadorDeDia extends StatelessWidget {
  final DateTime dia;

  const _SeparadorDeDia({required this.dia});

  String _rotulo() {
    final hoje = DateTime.now();
    final ontem = hoje.subtract(const Duration(days: 1));
    bool mesmoDia(DateTime a, DateTime b) =>
        a.year == b.year && a.month == b.month && a.day == b.day;
    if (mesmoDia(dia, hoje)) return 'Hoje';
    if (mesmoDia(dia, ontem)) return 'Ontem';
    return DateFormat('dd/MM/yyyy').format(dia);
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: AppSpacing.sm),
      child: Center(
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
          // `ws-daysep`: a etiqueta branca em caixa alta sobre o fundo bege.
          decoration: BoxDecoration(
            color: colors.card,
            borderRadius: AppRadius.md,
            boxShadow: const [
              BoxShadow(
                color: Color(0x14000000),
                blurRadius: 1,
                offset: Offset(0, 1),
              ),
            ],
          ),
          child: Text(
            _rotulo().toUpperCase(),
            style: TextStyle(
              fontSize: 10,
              fontWeight: FontWeight.w600,
              letterSpacing: 0.8,
              color: colors.fgMuted,
            ),
          ),
        ),
      ),
    );
  }
}

/// P2 — o trecho que a próxima mensagem vai citar, com o X para desistir.
class _BarraDeCitacao extends StatelessWidget {
  final MensagemThread mensagem;
  final VoidCallback aoCancelar;

  const _BarraDeCitacao({required this.mensagem, required this.aoCancelar});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      margin: const EdgeInsets.fromLTRB(
        AppSpacing.sm,
        0,
        AppSpacing.sm,
        AppSpacing.xs,
      ),
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
      decoration: BoxDecoration(
        color: colors.chip,
        borderRadius: AppRadius.card,
        border: Border(left: BorderSide(color: colors.accent, width: 3)),
      ),
      child: Row(
        children: [
          const Icon(Icons.reply, size: 16),
          const SizedBox(width: AppSpacing.sm),
          Expanded(
            // Conteúdo de mensagem é PII: aqui só aparece na tela.
            child: Text(
              mensagem.conteudo,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
          IconButton(
            icon: const Icon(Icons.close, size: 18),
            tooltip: 'Cancelar resposta',
            onPressed: aoCancelar,
          ),
        ],
      ),
    );
  }
}

/// P3 — "digitando..." / "gravando áudio..." do contato.
class _AvisoDePresenca extends StatelessWidget {
  final String situacao;

  const _AvisoDePresenca({required this.situacao});

  @override
  Widget build(BuildContext context) {
    final texto = situacao == 'recording' ? 'gravando áudio…' : 'digitando…';
    return Padding(
      padding: const EdgeInsets.fromLTRB(
        AppSpacing.md,
        AppSpacing.xs,
        AppSpacing.md,
        0,
      ),
      child: Row(
        children: [
          Icon(
            situacao == 'recording' ? Icons.mic : Icons.more_horiz,
            size: 14,
            color: context.colors.fgMuted,
          ),
          const SizedBox(width: AppSpacing.xs),
          Text(
            texto,
            style: Theme.of(context).textTheme.labelSmall?.copyWith(
              color: context.colors.fgMuted,
              fontStyle: FontStyle.italic,
            ),
          ),
        ],
      ),
    );
  }
}
