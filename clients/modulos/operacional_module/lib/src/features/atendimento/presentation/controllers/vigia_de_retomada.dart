import 'dart:async';
import 'dart:developer' as developer;

/// Avisa quando o computador volta de uma suspensão (ou hibernação).
///
/// Durante a suspensão nada roda: o socket do stream morre sem aviso e o access
/// token vence. Na volta, esperar o vigia de silêncio (3 batimentos) e o
/// backoff deixava o quadro parado por mais de um minuto, e a tela mostrava
/// "Tentar novamente" como se a ação fosse da pessoa.
///
/// A detecção é pelo salto do relógio: um timer curto confere quanto tempo
/// passou entre um disparo e outro. Na suspensão o relógio de parede anda e o
/// processo não, então o disparo seguinte vê um intervalo muito maior que o
/// esperado. É Dart puro (sem canal nativo) e não depende de o runner repassar
/// `WM_POWERBROADCAST`. Não serve para a Web: o navegador segura os timers de
/// aba em segundo plano, e o atraso pareceria retomada.
///
/// O timer só existe enquanto alguém escuta [retomadas]: o quadro e a conversa
/// assinam ao abrir o stream e cancelam ao fechar.
final class VigiaDeRetomada {
  final DateTime Function() _agora;
  final Duration _intervalo;
  final Duration _tolerancia;

  VigiaDeRetomada({
    DateTime Function()? agora,
    Duration intervalo = const Duration(seconds: 5),
    Duration tolerancia = const Duration(seconds: 30),
  }) : _agora = agora ?? DateTime.now,
       _intervalo = intervalo,
       _tolerancia = tolerancia;

  late final StreamController<void> _retomadas =
      StreamController<void>.broadcast(onListen: _ligar, onCancel: _desligar);

  Timer? _relogio;
  DateTime? _ultimaConferencia;

  /// Um aviso por retomada detectada.
  Stream<void> get retomadas => _retomadas.stream;

  void _ligar() {
    _ultimaConferencia = _agora();
    _relogio?.cancel();
    _relogio = Timer.periodic(_intervalo, (_) => _conferir());
  }

  void _desligar() {
    _relogio?.cancel();
    _relogio = null;
    _ultimaConferencia = null;
  }

  void _conferir() {
    final agora = _agora();
    final anterior = _ultimaConferencia ?? agora;
    _ultimaConferencia = agora;
    final passou = agora.difference(anterior);
    // Relógio que volta (acerto de hora) dá negativo e não conta.
    if (passou <= _intervalo + _tolerancia) return;
    developer.log(
      'retomada detectada; avisando quem assina o tempo real',
      name: 'operacional_module.retomada',
      error: 'salto=${passou.inSeconds}s',
    );
    _retomadas.add(null);
  }
}
