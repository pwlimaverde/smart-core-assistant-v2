import 'dart:async';
import 'dart:developer' as developer;

import 'package:presentation_module/presentation_module.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/errors/atendimento_errors.dart';
import '../../domain/model/atendimento_evento.dart';
import '../../domain/model/atendimento_resumo.dart';
import '../../domain/model/quadro.dart';
import '../../domain/parameters/list_atendimentos_parameters.dart';
import '../../domain/parameters/move_atendimento_etapa_parameters.dart';
import '../../domain/parameters/quadro_operacao_parameters.dart';
import '../../domain/parameters/quadro_parameters.dart';
import '../../domain/streams/atendimento_evento_stream.dart';
import '../../domain/usecases/atendimento_usecases.dart';
import 'assinatura_realtime.dart';
import 'kanban_state.dart';

/// Controller do Kanban.
///
/// Orquestra estado; nenhum I/O direto (fala só com os usecases). Mover um
/// card aplica a mudança OTIMISTA na etapa local e confirma com o servidor —
/// se o RPC falhar (ex.: RBAC fino de fluxo barrando), reverte para o snapshot
/// anterior e devolve o erro da operação para a UI exibir.
///
/// Também assina o stream realtime para refletir movimentos feitos por outros
/// atendentes/abas: cada evento recarrega a fila (debounced, para não disparar
/// uma rajada de RPCs quando vários eventos chegam juntos).
// ignore_for_file: prefer_initializing_formals

/// B5 — uma conversa que o rodízio atribuiu a quem está logado.
typedef AtribuicaoRecebida = ({int atendimentoId, String fluxo});

final class KanbanController extends BaseController<KanbanViewModel> {
  final ListAtendimentosUsecase _listUsecase;
  final MoveAtendimentoEtapaUsecase _moveUsecase;
  final ListFluxosUsecase _fluxosUsecase;
  final ListColunasUsecase _colunasUsecase;
  final SetAtendimentoStatusUsecase _statusUsecase;

  /// P4 — as operações do supervisor sobre o cartão. Opcionais: nos testes de
  /// tela nem todas estão registradas, e o quadro tem de abrir assim mesmo.
  final AtribuirAtendimentoUsecase? _atribuirUsecase;
  final DefinirPrioridadeUsecase? _prioridadeUsecase;
  final TransferirParaFluxoUsecase? _transferirUsecase;
  final ExportarQuadroUsecase? _exportarUsecase;

  /// P16 — conclui a revisão de uma resposta da IA.
  final MarcarRevisadoUsecase? _revisadoUsecase;

  /// Fonte de eventos realtime (opcional — testes de unidade do controller não
  /// precisam abrir stream).
  final AtendimentoEventoStream? eventos;

  /// B5 — quem é o usuário da sessão, para reconhecer a conversa atribuída a
  /// ele. Entra por função, como o menu: a sessão é do `login_module`, que
  /// este módulo não conhece.
  final int? Function()? usuarioAtual;

  /// Avisos de retomada do computador (`VigiaDeRetomada`): o quadro reabre o
  /// stream e recarrega na volta da suspensão, sem esperar o vigia de silêncio.
  final Stream<void>? retomadas;

  final _atribuicoes = StreamController<AtribuicaoRecebida>.broadcast();

  /// P6 — o relógio que marca quando cada URL de foto foi obtida. Entra por
  /// função para o teste envelhecer a URL sem esperar 48 minutos.
  final DateTime Function() _agora;

  /// P6 (C17) — a URL assinada da foto vale 3600 s; acima de 80% disso a URL
  /// antiga é trocada pela nova mesmo sendo o mesmo objeto.
  static const frescorDaFoto = Duration(seconds: 2880);

  /// Teto do quadro inteiro. O padrão de 50 escondia as conversas mais antigas
  /// (resolvidas) até alguém buscar por elas.
  static const limiteDoQuadro = 1000;

  /// P6 (C17) — por cartão, a URL da foto que está na tela e quando ela foi
  /// obtida. Cada recarga do quadro traz uma assinatura nova; trocar a URL
  /// é baixar a imagem de novo e o avatar piscar.
  final _fotosNaTela = <int, ({String url, DateTime obtidaEm})>{};

  /// P1 — o recorte da lista, como na v1: texto livre, "minhas" e "não lidas".
  String _busca = '';
  bool _somenteMeus = false;
  bool _somenteNaoLidas = false;

  /// P16 — só os cartões com resposta da IA a conferir. Filtro local: o
  /// quadro já está carregado, e a marca vem em cada cartão.
  bool _somenteRevisar = false;
  Timer? _debounceBusca;

  String get busca => _busca;
  bool get somenteMeus => _somenteMeus;
  bool get somenteNaoLidas => _somenteNaoLidas;
  bool get somenteRevisar => _somenteRevisar;

  /// Há algum filtro ativo — a tela usa para oferecer o "limpar".
  bool get temFiltro =>
      _busca.isNotEmpty || _somenteMeus || _somenteNaoLidas || _somenteRevisar;

  /// Conversas que o rodízio acabou de atribuir **a quem está logado**.
  ///
  /// As dos colegas não aparecem aqui: o quadro recarrega para todo mundo, mas
  /// o aviso é só para quem recebeu.
  Stream<AtribuicaoRecebida> get atribuicoes => _atribuicoes.stream;

  KanbanController({
    this.eventos,
    this.usuarioAtual,
    this.retomadas,
    required ListAtendimentosUsecase listUsecase,
    required MoveAtendimentoEtapaUsecase moveUsecase,
    required ListFluxosUsecase fluxosUsecase,
    required ListColunasUsecase colunasUsecase,
    required SetAtendimentoStatusUsecase statusUsecase,
    AtribuirAtendimentoUsecase? atribuirUsecase,
    DefinirPrioridadeUsecase? prioridadeUsecase,
    TransferirParaFluxoUsecase? transferirUsecase,
    ExportarQuadroUsecase? exportarUsecase,
    MarcarRevisadoUsecase? revisadoUsecase,
    DateTime Function()? agora,
  }) : _agora = agora ?? DateTime.now,
       _revisadoUsecase = revisadoUsecase,
       _atribuirUsecase = atribuirUsecase,
       _prioridadeUsecase = prioridadeUsecase,
       _transferirUsecase = transferirUsecase,
       _exportarUsecase = exportarUsecase,
       _listUsecase = listUsecase,
       _moveUsecase = moveUsecase,
       _fluxosUsecase = fluxosUsecase,
       _colunasUsecase = colunasUsecase,
       _statusUsecase = statusUsecase {
    final fonte = eventos;
    if (fonte != null) _assinarStream(fonte);
  }

  int? _fluxoAtual;
  List<FluxoDoQuadro> _fluxos = const [];
  List<ColunaDoQuadro> _colunas = const [];
  AssinaturaRealtime? _realtime;
  Timer? _debounce;

  void _assinarStream(AtendimentoEventoStream eventos) {
    // A reconexão é a mesma do chat: antes o quadro parava de se atualizar na
    // primeira queda do stream (deploy, rede) até alguém recarregar a página.
    final realtime = AssinaturaRealtime(
      fonte: eventos,
      aoReceber: _aoReceberEvento,
      // O que mudou durante a queda não veio pelo stream.
      aoReconectar: _agendarRecargaAposEvento,
      nomeDoLog: 'operacional_module.kanban',
      retomadas: retomadas,
    );
    _realtime = realtime;
    realtime.abrir();
  }

  /// Eventos de negócio (confirmação e batimento ficam na
  /// [AssinaturaRealtime] e não recarregam o quadro).
  void _aoReceberEvento(AtendimentoEvento evento) {
    _avisarSeForMinha(evento);
    // P6 — `contato.foto_atualizada` não traz atendimento: o quadro
    // recarrega pelo mesmo debounce e o cartão do contato recebe a URL do
    // objeto novo (outro caminho no storage, então a regra do C17 troca).
    if (evento.tipo == 'contato.foto_atualizada') {
      developer.log(
        'foto de contato atualizada; recarregando o quadro',
        name: 'operacional_module.contatos',
        level: 500,
      );
    }
    _agendarRecargaAposEvento();
  }

  /// Debounce curto: agrupa eventos que chegam em rajada (ex.: várias
  /// mensagens seguidas) num único recarregamento da fila.
  void _agendarRecargaAposEvento() {
    if (isClosed) return;
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 400), recarregarAposEvento);
  }

  /// B5 — repassa o aviso de atribuição quando o destinatário é a sessão atual.
  void _avisarSeForMinha(AtendimentoEvento evento) {
    if (evento.tipo != 'atendimento.atribuido') return;
    final eu = usuarioAtual?.call();
    final destinatario = evento.payload['usuario_id'];
    final atendimentoId = evento.atendimentoId;
    if (eu == null || atendimentoId == null) return;
    if (destinatario is! num || destinatario.toInt() != eu) return;
    final AtribuicaoRecebida atribuicao = (
      atendimentoId: atendimentoId,
      fluxo: '${evento.payload['fluxo_nome'] ?? ''}',
    );
    _atribuicoes.add(atribuicao);
  }

  @override
  Future<void> close() {
    _debounce?.cancel();
    _debounceBusca?.cancel();
    _realtime?.encerrar();
    _atribuicoes.close();
    return super.close();
  }

  /// Monta o quadro: descobre os fluxos, abre um deles e carrega as conversas.
  ///
  /// A lista de fluxos só é buscada uma vez — é configuração, muda raramente, e
  /// rebuscá-la a cada recarga da fila triplicaria as idas ao servidor durante
  /// uma rajada de mensagens.
  Future<void> carregar({int? fluxoId}) async {
    if (_fluxos.isEmpty) {
      final res = await _fluxosUsecase(noParams);
      if (res case Success(:final value)) _fluxos = value;
    }

    final escolhido =
        fluxoId ??
        _fluxoAtual ??
        (_fluxos.isNotEmpty ? _fluxos.first.id : null);
    if (escolhido != _fluxoAtual) {
      _fluxoAtual = escolhido;
      _colunas = const [];
    }

    if (escolhido != null && _colunas.isEmpty) {
      final res = await _colunasUsecase(
        ListColunasParameters(fluxoId: escolhido),
      );
      if (res case Success(:final value)) _colunas = value;
    }

    await execute(() => _montar(escolhido));
  }

  /// Troca o quadro aberto.
  Future<void> abrirQuadro(int fluxoId) => carregar(fluxoId: fluxoId);

  /// P1 — digitar na busca. Recarrega depois de uma pausa: sem isso, uma
  /// palavra de oito letras viraria oito consultas ao servidor.
  void digitarBusca(String texto) {
    _busca = texto;
    _debounceBusca?.cancel();
    _debounceBusca = Timer(const Duration(milliseconds: 350), () => carregar());
  }

  /// P1 — liga/desliga os filtros combináveis. Recarrega na hora: é um clique,
  /// não uma rajada.
  Future<void> alternarFiltro({bool? meus, bool? naoLidas, bool? revisar}) {
    if (meus != null) _somenteMeus = meus;
    if (naoLidas != null) _somenteNaoLidas = naoLidas;
    if (revisar != null) _somenteRevisar = revisar;
    return carregar();
  }

  /// P16 — o atendente conferiu a resposta que a IA deu com pouca confiança.
  Future<QuadroOperacaoError?> marcarRevisado(int atendimentoId) async {
    final usecase = _revisadoUsecase;
    if (usecase == null) return null;
    final res = await usecase(
      MarcarRevisadoParameters(atendimentoId: atendimentoId),
    );
    return switch (res) {
      Success() => await _recarregarERetornar(),
      Failure(:final error) => error,
    };
  }

  /// P4 — põe a conversa na mão de alguém (ou devolve para a fila).
  ///
  /// Recarrega o quadro no sucesso: o cartão muda de dono e, com o filtro
  /// "minhas" ligado, pode até sair da tela — é o comportamento certo.
  Future<QuadroOperacaoError?> atribuir({
    required int atendimentoId,
    int? atendenteId,
    bool devolverParaFila = false,
  }) async {
    final usecase = _atribuirUsecase;
    if (usecase == null) return null;
    final res = await usecase(
      AtribuirAtendimentoParameters(
        atendimentoId: atendimentoId,
        atendenteId: atendenteId,
        devolverParaFila: devolverParaFila,
      ),
    );
    return switch (res) {
      Success(:final value) =>
        value
            ? await _recarregarERetornar()
            // O servidor não roubou a conversa de quem já a tinha; a tela
            // precisa dizer isso, senão parece que o clique não funcionou.
            : const QuadroOperacaoRecusada(
                'A conversa já está com outro atendente.',
              ),
      Failure(:final error) => error,
    };
  }

  /// P4 — urgência do cartão.
  Future<QuadroOperacaoError?> definirPrioridade({
    required int atendimentoId,
    required String prioridade,
  }) async {
    final usecase = _prioridadeUsecase;
    if (usecase == null) return null;
    final res = await usecase(
      DefinirPrioridadeParameters(
        atendimentoId: atendimentoId,
        prioridade: prioridade,
      ),
    );
    return switch (res) {
      Success() => await _recarregarERetornar(),
      Failure(:final error) => error,
    };
  }

  /// P4 — leva a conversa para outro fluxo. Devolve o nome do destino.
  Future<(String?, QuadroOperacaoError?)> transferirParaFluxo({
    required int atendimentoId,
    required int fluxoId,
  }) async {
    final usecase = _transferirUsecase;
    if (usecase == null) return (null, null);
    final res = await usecase(
      TransferirParaFluxoParameters(
        atendimentoId: atendimentoId,
        fluxoId: fluxoId,
      ),
    );
    return switch (res) {
      Success(:final value) => (value, await _recarregarERetornar()),
      Failure(:final error) => (null, error),
    };
  }

  /// P4 — o quadro em CSV, no recorte que está na tela.
  Future<(List<int>?, QuadroOperacaoError?)> exportar() async {
    final usecase = _exportarUsecase;
    if (usecase == null) return (null, null);
    final res = await usecase(
      ExportarQuadroParameters(
        busca: _busca.trim(),
        somenteMeus: _somenteMeus,
        somenteNaoLidos: _somenteNaoLidas,
      ),
    );
    return switch (res) {
      Success(:final value) => (value, null),
      Failure(:final error) => (null, error),
    };
  }

  Future<QuadroOperacaoError?> _recarregarERetornar() async {
    await carregar();
    return null;
  }

  /// P1 — volta ao quadro inteiro.
  Future<void> limparFiltros() {
    _debounceBusca?.cancel();
    _busca = '';
    _somenteMeus = false;
    _somenteNaoLidas = false;
    _somenteRevisar = false;
    return carregar();
  }

  Future<ReturnSuccessOrError<KanbanViewModel, ListAtendimentosError>> _montar(
    int? fluxoId,
  ) async {
    // Sem filtro de status: o quadro mostra a conversa em qualquer coluna, e
    // filtrar por "fila" deixaria as colunas de trabalho e finalização vazias.
    final res = await _listUsecase(
      ListAtendimentosParameters(
        status: '',
        limit: limiteDoQuadro,
        busca: _busca.trim(),
        somenteMeus: _somenteMeus,
        somenteNaoLidos: _somenteNaoLidas,
      ),
    );
    final agora = _agora();
    return switch (res) {
      Success(:final value) => Success(
        KanbanViewModel(
          fluxoId: fluxoId,
          fluxos: _fluxos,
          colunas: _colunas,
          porEtapa: KanbanViewModel.agruparPorEtapa([
            for (final a in value)
              if (_doQuadro(a, fluxoId) &&
                  (!_somenteRevisar || a.revisaoPendente))
                _comFotoEstavel(a, agora),
          ]),
        ),
      ),
      Failure(:final error) => Failure(error),
    };
  }

  /// P6 (C17) — mantém a URL da foto que já está na tela enquanto ela serve:
  /// mesmo objeto (mesmo caminho no storage; a assinatura muda só na query
  /// string) e obtida há menos de [frescorDaFoto]. Fora disso, a URL nova
  /// entra e passa a ser a referência, com o instante de agora.
  AtendimentoResumo _comFotoEstavel(AtendimentoResumo a, DateTime agora) {
    final nova = a.contatoFotoUrl;
    if (nova.isEmpty) {
      _fotosNaTela.remove(a.id);
      return a;
    }
    final antiga = _fotosNaTela[a.id];
    if (antiga != null &&
        _mesmoObjeto(antiga.url, nova) &&
        agora.difference(antiga.obtidaEm) < frescorDaFoto) {
      return antiga.url == nova ? a : a.copyWith(contatoFotoUrl: antiga.url);
    }
    _fotosNaTela[a.id] = (url: nova, obtidaEm: agora);
    return a;
  }

  static bool _mesmoObjeto(String antiga, String nova) {
    final caminhoAntigo = Uri.tryParse(antiga)?.path;
    final caminhoNovo = Uri.tryParse(nova)?.path;
    return caminhoAntigo != null &&
        caminhoAntigo.isNotEmpty &&
        caminhoAntigo == caminhoNovo;
  }

  /// Se a conversa pertence ao quadro aberto.
  ///
  /// A lista vem do tenant inteiro, e sem este recorte as conversas dos
  /// outros fluxos apareciam no quadro — numa etapa que ele não tem, e por
  /// isso numa coluna "Sem coluna" que o fluxo não possui. A conversa sem
  /// fluxo nenhum (chegou antes de haver um) continua em qualquer quadro:
  /// escondê-la faria sumir atendimento de verdade.
  static bool _doQuadro(AtendimentoResumo a, int? fluxoId) =>
      fluxoId == null ||
      a.fluxoAtendimentoId == null ||
      a.fluxoAtendimentoId == fluxoId;

  /// B6 — a conversa foi aberta: o número do cartão some na hora, sem esperar
  /// a próxima recarga. O servidor marca a leitura quando o fim da conversa
  /// aparece; se a marcação falhar, a próxima recarga devolve o número.
  void zerarNaoLidas(int atendimentoId) {
    final atual = state;
    if (atual is! SuccessState<KanbanViewModel>) return;
    final porEtapa = atual.data.porEtapa;
    final temNaoLidas = porEtapa.values.any(
      (lista) => lista.any((a) => a.id == atendimentoId && a.naoLidas > 0),
    );
    if (!temNaoLidas) return;
    final mapa = {
      for (final MapEntry(key: etapa, value: lista) in porEtapa.entries)
        etapa: [
          for (final a in lista)
            a.id == atendimentoId ? a.copyWith(naoLidas: 0) : a,
        ],
    };
    emit(SuccessState(atual.data.copyWith(porEtapa: mapa)));
  }

  /// Aplica um evento realtime recarregando a fila — reaproveita [carregar] em
  /// vez de reconciliar localmente, mantendo o quadro sempre consistente com o
  /// servidor.
  Future<void> recarregarAposEvento() => carregar();

  /// Move [atendimentoId] para [etapaDestinoId] (drop de um card numa coluna).
  ///
  /// Atualização otimista: o card já aparece na coluna destino antes da
  /// confirmação do servidor. Em caso de erro (ex.: RBAC de fluxo negado),
  /// desfaz o movimento local e devolve o erro para a UI exibir, sem perder o
  /// restante do estado carregado.
  Future<MoveAtendimentoEtapaError?> moverCard({
    required int atendimentoId,
    required int etapaOrigemId,
    required int etapaDestinoId,
  }) async {
    final atual = state;
    if (atual is! SuccessState<KanbanViewModel>) return null;
    final vm = atual.data;

    final origemLista = List<AtendimentoResumo>.of(
      vm.porEtapa[etapaOrigemId] ?? const <AtendimentoResumo>[],
    );
    final index = origemLista.indexWhere((a) => a.id == atendimentoId);
    if (index == -1) return null;
    final atendimento = origemLista.removeAt(index);

    // O status acompanha a coluna, aqui e no servidor. Aplicar já no otimismo
    // evita uma ida extra só para reler o que se sabe -- e evita o cartão
    // aparecer na coluna de finalização ainda marcado como "na fila".
    final destino = vm.colunas.where((c) => c.id == etapaDestinoId).firstOrNull;
    final destinoLista =
        List<AtendimentoResumo>.of(
          vm.porEtapa[etapaDestinoId] ?? const <AtendimentoResumo>[],
        )..add(
          atendimento.copyWith(
            etapaAtualId: etapaDestinoId,
            status: destino?.statusResultante,
          ),
        );

    final novoMapa = Map<int, List<AtendimentoResumo>>.of(vm.porEtapa)
      ..[etapaOrigemId] = origemLista
      ..[etapaDestinoId] = destinoLista;

    emit(
      SuccessState(
        vm.copyWith(porEtapa: novoMapa, movendoAtendimentoId: atendimentoId),
      ),
    );

    final res = await _moveUsecase(
      MoveAtendimentoEtapaParameters(
        atendimentoId: atendimentoId,
        etapaDestinoId: etapaDestinoId,
      ),
    );

    if (res case Failure(:final error)) {
      // Reverte: recoloca o atendimento na coluna de origem.
      final desfeitoOrigem = List<AtendimentoResumo>.of(
        novoMapa[etapaOrigemId] ?? const <AtendimentoResumo>[],
      )..add(atendimento);
      final desfeitoDestino = List<AtendimentoResumo>.of(
        novoMapa[etapaDestinoId] ?? const <AtendimentoResumo>[],
      )..removeWhere((a) => a.id == atendimentoId);
      final mapaRevertido = Map<int, List<AtendimentoResumo>>.of(novoMapa)
        ..[etapaOrigemId] = desfeitoOrigem
        ..[etapaDestinoId] = desfeitoDestino;
      emit(
        SuccessState(vm.copyWith(porEtapa: mapaRevertido, limparMovendo: true)),
      );
      return error;
    }

    final atualPosMove = state;
    if (atualPosMove is SuccessState<KanbanViewModel>) {
      emit(SuccessState(atualPosMove.data.copyWith(limparMovendo: true)));
    }
    return null;
  }

  /// Muda o estado do atendimento. O servidor move o cartão junto; aqui só se
  /// recarrega para ver onde ele parou.
  Future<SetStatusError?> definirStatus({
    required int atendimentoId,
    required String status,
    String motivo = '',
  }) async {
    final res = await _statusUsecase(
      SetAtendimentoStatusParameters(
        atendimentoId: atendimentoId,
        status: status,
        motivo: motivo,
      ),
    );
    if (res case Failure(:final error)) return error;
    await recarregarAposEvento();
    return null;
  }
}
