import 'dart:async';
import 'dart:developer' as developer;
import 'dart:math';

import '../../domain/model/atendimento_evento.dart';
import '../../domain/streams/atendimento_evento_stream.dart';
import 'chat_state.dart';

/// Assinatura do `StreamAtendimentos` com reconexão, compartilhada pelo chat e
/// pelo quadro.
///
/// - Reconecta com **backoff exponencial + jitter** quando o stream cai (erro
///   ou fim).
/// - `stream.conectado` e `stream.ping` (eventos de controle do servidor)
///   marcam a conexão como viva e não chegam a [aoReceber].
/// - Vigia de silêncio: depois que o servidor anuncia o batimento, 3
///   intervalos sem batimento derrubam e reabrem o stream (conexão meio
///   aberta não avisa erro nem fim). Servidor sem batimento nunca arma o vigia.
/// - Depois de uma queda, a primeira notícia do servidor chama [aoReconectar]:
///   o que aconteceu durante a queda não veio pelo stream.
/// - Retomada do computador (aviso em `retomadas`, ver `VigiaDeRetomada`):
///   reabre na hora, com o backoff zerado, sem esperar o vigia de silêncio. A
///   abertura passa pelo interceptor, que renova o access vencido antes.
///
/// Logs só com tentativa/tipo, NUNCA o payload (pode carregar mensagem/PII).
final class AssinaturaRealtime {
  final AtendimentoEventoStream _fonte;
  final void Function(AtendimentoEvento evento) _aoReceber;
  final void Function(ChatConnectionStatus status)? _aoMudarStatus;
  final void Function()? _aoReconectar;
  final String _nomeDoLog;
  final Random _random;

  /// Avisos de retomada do computador; `null` onde ninguém vigia (testes, app
  /// que não registrou o `VigiaDeRetomada`).
  final Stream<void>? _retomadas;

  /// Private named parameters (Dart 3.12), como no `ChatController`: o
  /// chamador usa `fonte`/`aoReceber`/..., os campos ficam privados.
  AssinaturaRealtime({
    required this._fonte,
    required this._aoReceber,
    this._aoMudarStatus,
    this._aoReconectar,
    this._nomeDoLog = 'operacional_module.realtime',
    this._retomadas,
    Random? random,
  }) : _random = random ?? Random();

  static const _backoffBase = Duration(seconds: 1);
  static const _backoffMax = Duration(seconds: 30);

  /// Batimentos perdidos tolerados antes de dar o stream por morto.
  static const _batimentosTolerados = 3;

  StreamSubscription<AtendimentoEvento>? _subscription;
  Timer? _reconnectTimer;
  Timer? _vigia;
  StreamSubscription<void>? _retomadaSub;
  int _tentativa = 0;
  bool _encerrada = true;

  /// Houve queda desde a última notícia do servidor.
  bool _houveQueda = false;

  /// Abre (ou reabre do zero) a assinatura.
  void abrir() {
    _encerrada = false;
    _tentativa = 0;
    _houveQueda = false;
    _reconnectTimer?.cancel();
    _retomadaSub ??= _retomadas?.listen((_) => _aoRetomar());
    _conectar();
  }

  /// Encerra de vez: sem reconexão pendente, vigia nem escuta de retomada.
  void encerrar() {
    _encerrada = true;
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    _desarmarVigia();
    _retomadaSub?.cancel();
    _retomadaSub = null;
    _subscription?.cancel();
    _subscription = null;
  }

  /// O computador voltou da suspensão: a conexão quase certamente morreu sem
  /// avisar, e o que chegou nesse meio-tempo não veio pelo stream. Reabre já,
  /// como primeira tentativa (backoff zerado), e marca a queda para a primeira
  /// notícia do servidor recarregar a tela.
  void _aoRetomar() {
    if (_encerrada) return;
    developer.log(
      'retomada do computador; reabrindo o stream de atendimentos',
      name: _nomeDoLog,
    );
    _reconnectTimer?.cancel();
    _reconnectTimer = null;
    _tentativa = 0;
    _houveQueda = true;
    _conectar();
  }

  void _conectar() {
    _subscription?.cancel();
    _desarmarVigia();
    _aoMudarStatus?.call(ChatConnectionStatus.conectando);
    _subscription = _fonte.abrir().listen(
      _aoEvento,
      onError: _aoFalhar,
      onDone: _aoEncerrar,
      cancelOnError: true,
    );
  }

  void _aoEvento(AtendimentoEvento evento) {
    if (_encerrada) return;
    // Evento do motor local (Windows) não prova nada sobre o servidor: vai
    // para quem assina e não mexe no estado da conexão.
    if (evento.local) {
      _aoReceber(evento);
      return;
    }
    _aoMudarStatus?.call(ChatConnectionStatus.conectado);
    // A confirmação chega logo na abertura, até de um stream que cai em
    // seguida: zerar a tentativa por ela faria o backoff nunca crescer. O
    // batimento e o evento de negócio provam que o stream ficou de pé.
    if (evento.tipo != AtendimentoEvento.tipoConectado) _tentativa = 0;
    if (_houveQueda) {
      _houveQueda = false;
      _aoReconectar?.call();
    }
    if (evento.ehDeControle) {
      final intervalo = evento.intervaloDoPing;
      if (intervalo != null) _rearmarVigia(intervalo);
      return;
    }
    _aoReceber(evento);
  }

  /// Só o batimento rearma: ele chega no mesmo ritmo com ou sem movimento.
  void _rearmarVigia(Duration intervalo) {
    _vigia?.cancel();
    _vigia = Timer(intervalo * _batimentosTolerados, _aoSilenciar);
  }

  void _desarmarVigia() {
    _vigia?.cancel();
    _vigia = null;
  }

  void _aoSilenciar() {
    _vigia = null;
    if (_encerrada) return;
    developer.log(
      'stream de atendimentos sem batimento; agendando reconexão',
      name: _nomeDoLog,
      error: 'tentativa=$_tentativa',
    );
    _subscription?.cancel();
    _subscription = null;
    _agendarReconexao();
  }

  void _aoFalhar(Object error, StackTrace stackTrace) {
    developer.log(
      'stream de atendimentos caiu; agendando reconexão',
      name: _nomeDoLog,
      error: 'tentativa=$_tentativa',
    );
    _agendarReconexao();
  }

  void _aoEncerrar() {
    if (_encerrada) return;
    _agendarReconexao();
  }

  void _agendarReconexao() {
    if (_encerrada) return;
    _desarmarVigia();
    _houveQueda = true;
    _aoMudarStatus?.call(ChatConnectionStatus.reconectando);
    _tentativa++;
    final delay = _proximoBackoff(_tentativa);
    _reconnectTimer?.cancel();
    _reconnectTimer = Timer(delay, () {
      if (!_encerrada) _conectar();
    });
  }

  /// Backoff exponencial (base 1s, teto 30s) com jitter de até 20% para
  /// evitar reconexões sincronizadas de múltiplos clientes.
  Duration _proximoBackoff(int tentativa) {
    final expoente = min(tentativa - 1, 10);
    final exponencial = _backoffBase * pow(2, expoente).toInt();
    final limitado = exponencial > _backoffMax ? _backoffMax : exponencial;
    final jitterMs = (_random.nextDouble() * 0.2 * limitado.inMilliseconds)
        .toInt();
    return limitado + Duration(milliseconds: jitterMs);
  }
}
