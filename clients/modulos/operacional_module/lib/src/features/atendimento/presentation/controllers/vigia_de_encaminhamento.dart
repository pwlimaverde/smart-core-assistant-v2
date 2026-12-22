import 'dart:async';

import '../../domain/model/atendimento_evento.dart';
import '../../domain/model/encaminhamento.dart';
import '../../domain/model/mensagem_thread.dart';
import '../../domain/streams/atendimento_evento_stream.dart';
import 'assinatura_realtime.dart';

/// Acompanha por alguns minutos a entrega das mensagens encaminhadas.
///
/// As mensagens saem em conversas que não estão na tela: sem isto, uma falha
/// do provedor só apareceria a quem abrisse cada destino. Tem assinatura
/// própria porque a conversa de origem pode ser fechada antes do fim.
final class VigiaDeEncaminhamento {
  /// Mensagem criada → atendimento de destino.
  final Map<int, int> _pendentes;
  final void Function(int atendimentoId) _aoFalhar;
  late final AssinaturaRealtime _realtime;
  Timer? _fim;

  VigiaDeEncaminhamento({
    required AtendimentoEventoStream eventos,
    required List<ResultadoDoEncaminhamento> aceitos,
    required this._aoFalhar,
  }) : _pendentes = {
         for (final r in aceitos)
           for (final id in r.mensagemIds) id: r.atendimentoId,
       } {
    _realtime = AssinaturaRealtime(
      fonte: eventos,
      aoReceber: _aoReceber,
      nomeDoLog: 'operacional_module.encaminhamento',
    );
  }

  static const duracao = Duration(minutes: 3);

  /// Os envios saem espaçados (até 7 s cada): cada mensagem a mais estende a
  /// espera.
  static const porMensagem = Duration(seconds: 10);

  void iniciar() {
    if (_pendentes.isEmpty) return;
    _fim = Timer(duracao + porMensagem * (_pendentes.length - 1), encerrar);
    _realtime.abrir();
  }

  void encerrar() {
    _fim?.cancel();
    _fim = null;
    _realtime.encerrar();
  }

  void _aoReceber(AtendimentoEvento evento) {
    if (evento.tipo != 'mensagem.status_atualizado') return;
    final (id, status) = (
      evento.payload['mensagem_id'],
      evento.payload['status'],
    );
    if (id is! num || status is! String) return;
    final entrega = StatusEntrega.derivar(statusEnvio: status);
    if (entrega == StatusEntrega.pendente) return;
    // Qualquer outro estado já é o desfecho que interessa: saiu ou falhou.
    final atendimentoId = _pendentes.remove(id.toInt());
    if (atendimentoId != null && entrega == StatusEntrega.falhou) {
      // Um aviso por conversa, mesmo que várias mensagens dela falhem.
      _pendentes.removeWhere((_, destino) => destino == atendimentoId);
      _aoFalhar(atendimentoId);
    }
    if (_pendentes.isEmpty) encerrar();
  }
}
