import 'dart:async';
import 'dart:developer' as developer;

import 'package:dependencies_module/dependencies_module.dart' show Uuid;
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:meta/meta.dart';
import 'package:return_success_or_error/return_success_or_error.dart';

import '../../domain/model/encaminhamento.dart';
import '../../domain/parameters/encaminhamento_parameters.dart';
import '../../domain/usecases/atendimento_usecases.dart';

/// Estado do diálogo de encaminhar.
@immutable
final class EncaminhamentoEstado {
  /// Resultado da busca atual.
  final List<DestinoDeEncaminhamento> destinos;

  /// Marcados, na ordem da escolha. Não dependem do que a busca mostra.
  final List<DestinoDeEncaminhamento> marcados;
  final bool buscando;
  final bool enviando;
  final String? erroDaBusca;
  final String? erroDoEnvio;

  /// Motivo por atendimento recusado. Com itens, o diálogo mostra só eles.
  final Map<int, String> recusados;

  /// Quantos destinos já foram aceitos neste diálogo.
  final int aceitos;

  const EncaminhamentoEstado({
    this.destinos = const [],
    this.marcados = const [],
    this.buscando = false,
    this.enviando = false,
    this.erroDaBusca,
    this.erroDoEnvio,
    this.recusados = const {},
    this.aceitos = 0,
  });

  bool get noLimite => marcados.length >= maximoDeDestinos;
  bool get podeEnviar => marcados.isNotEmpty && !enviando;

  /// Todos os destinos pedidos foram aceitos: o diálogo pode fechar.
  bool get concluido => aceitos > 0 && marcados.isEmpty && !enviando;

  EncaminhamentoEstado copyWith({
    List<DestinoDeEncaminhamento>? destinos,
    List<DestinoDeEncaminhamento>? marcados,
    bool? buscando,
    bool? enviando,
    String? Function()? erroDaBusca,
    String? Function()? erroDoEnvio,
    Map<int, String>? recusados,
    int? aceitos,
  }) => EncaminhamentoEstado(
    destinos: destinos ?? this.destinos,
    marcados: marcados ?? this.marcados,
    buscando: buscando ?? this.buscando,
    enviando: enviando ?? this.enviando,
    erroDaBusca: erroDaBusca == null ? this.erroDaBusca : erroDaBusca(),
    erroDoEnvio: erroDoEnvio == null ? this.erroDoEnvio : erroDoEnvio(),
    recusados: recusados ?? this.recusados,
    aceitos: aceitos ?? this.aceitos,
  );
}

/// Busca de destinos, escolha e envio do encaminhamento.
///
/// O texto da busca, os nomes e a legenda nunca vão para log.
final class EncaminhamentoController extends Cubit<EncaminhamentoEstado> {
  /// Todas da mesma conversa, na ordem dela.
  final List<int> _mensagemIds;
  final ListarDestinosEncaminhamentoUsecase _listar;
  final EncaminharMensagensUsecase _encaminhar;

  /// Destinos aceitos, assim que o servidor responde — também no resultado
  /// parcial, em que o diálogo continua aberto.
  final void Function(List<ResultadoDoEncaminhamento> aceitos)? _aoAceitar;
  final String Function() _novoId;

  EncaminhamentoController({
    required this._mensagemIds,
    required ListarDestinosEncaminhamentoUsecase listarUsecase,
    required EncaminharMensagensUsecase encaminharUsecase,
    this._aoAceitar,
    @visibleForTesting String Function()? novoId,
  }) : _listar = listarUsecase,
       _encaminhar = encaminharUsecase,
       _novoId = novoId ?? const Uuid().v7,
       super(const EncaminhamentoEstado());

  static const esperaDaBusca = Duration(milliseconds: 350);

  Timer? _espera;
  String _busca = '';

  /// Número da última busca pedida: resposta de uma anterior é descartada.
  int _pedidoDeBusca = 0;

  /// O pedido em aberto e o id dele. O mesmo pedido repetido reusa o id, para o
  /// servidor não enviar duas vezes; mudou a escolha ou a legenda, é outro.
  String? _actionId;
  String? _pedidoDoActionId;

  /// Os atendimentos abertos mais recentes.
  Future<void> carregar() => _procurar();

  /// Espera a digitação parar antes de perguntar ao servidor.
  void buscar(String texto) {
    _espera?.cancel();
    _busca = texto.trim();
    // Descarta já a resposta em andamento: ela é do texto anterior.
    _pedidoDeBusca++;
    _espera = Timer(esperaDaBusca, () => unawaited(_procurar()));
  }

  Future<void> _procurar() async {
    final pedido = ++_pedidoDeBusca;
    emit(state.copyWith(buscando: true, erroDaBusca: () => null));
    final resposta = await _listar(
      ListarDestinosEncaminhamentoParameters(
        mensagemId: _mensagemIds.first,
        busca: _busca,
      ),
    );
    if (isClosed || pedido != _pedidoDeBusca) return;
    switch (resposta) {
      case Success(:final value):
        emit(state.copyWith(destinos: value, buscando: false));
      case Failure(:final error):
        emit(
          state.copyWith(
            destinos: const [],
            buscando: false,
            erroDaBusca: () => error.message,
          ),
        );
    }
  }

  void alternar(DestinoDeEncaminhamento destino) {
    if (state.enviando) return;
    final marcados = [...state.marcados];
    if (!marcados.remove(destino)) {
      if (state.noLimite) return;
      marcados.add(destino);
    }
    emit(state.copyWith(marcados: marcados, erroDoEnvio: () => null));
  }

  /// [legenda] só com uma mídia; sem ela, cada mensagem leva a que já tem.
  Future<void> encaminhar([String? legenda]) async {
    if (!state.podeEnviar) return;
    final ids = [for (final d in state.marcados) d.atendimentoId];
    final texto = legenda?.trim();
    final pedido = '${ids.join(',')}|${texto ?? ''}';
    if (_actionId == null || _pedidoDoActionId != pedido) {
      _actionId = _novoId();
      _pedidoDoActionId = pedido;
    }
    emit(state.copyWith(enviando: true, erroDoEnvio: () => null));

    final resposta = await _encaminhar(
      EncaminharMensagensParameters(
        mensagemIds: _mensagemIds,
        atendimentoIds: ids,
        legenda: texto,
        actionId: _actionId!,
      ),
    );
    switch (resposta) {
      case Success(:final value):
        final aceitos = value.where((r) => r.aceito).toList();
        final recusados = {
          for (final r in value)
            if (!r.aceito) r.atendimentoId: r.motivo,
        };
        // Reenviar os recusados é um pedido novo.
        _actionId = null;
        developer.log(
          'mensagens encaminhadas',
          name: 'operacional_module.encaminhamento',
          error:
              'mensagens=${_mensagemIds.length} aceitos=${aceitos.length} '
              'recusados=${recusados.length}',
        );
        // Mesmo com o diálogo fechado: a entrega tem de ser acompanhada.
        if (aceitos.isNotEmpty) _aoAceitar?.call(aceitos);
        if (isClosed) return;
        emit(
          state.copyWith(
            enviando: false,
            aceitos: state.aceitos + aceitos.length,
            marcados: [
              for (final d in state.marcados)
                if (recusados.containsKey(d.atendimentoId)) d,
            ],
            recusados: recusados,
          ),
        );
      case Failure(:final error):
        if (isClosed) return;
        emit(state.copyWith(enviando: false, erroDoEnvio: () => error.message));
    }
  }

  @override
  Future<void> close() {
    _espera?.cancel();
    return super.close();
  }
}
