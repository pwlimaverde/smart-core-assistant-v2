import 'package:meta/meta.dart';

/// Evento realtime recebido do `StreamAtendimentos` (WS-6.3).
///
/// Espelha o `AtendimentoEvent` do contrato (`event_type`/`tenant_id`/`payload`
/// JSON) já decodificado para um mapa Dart. O `payload` nunca deve ser logado
/// em claro (pode carregar conteúdo de mensagem — PII).
@immutable
final class AtendimentoEvento {
  final String tipo;
  final String tenantId;
  final Map<String, Object?> payload;

  /// Veio do motor local (Windows), e não do servidor: não diz nada sobre a
  /// conexão realtime, só sobre o que este aparelho fez.
  final bool local;

  const AtendimentoEvento({
    required this.tipo,
    required this.tenantId,
    required this.payload,
    this.local = false,
  });

  /// Primeiro evento de todo stream: o servidor confirma a assinatura.
  static const tipoConectado = 'stream.conectado';

  /// Batimento periódico do servidor, com ou sem movimento no tenant.
  static const tipoPing = 'stream.ping';

  /// `atendimento_id` presente no payload, quando houver (a maioria dos
  /// eventos operacionais carrega este campo).
  int? get atendimentoId {
    final v = payload['atendimento_id'];
    if (v is int) return v;
    if (v is num) return v.toInt();
    return null;
  }

  /// Evento do próprio stream, não da operação: prova que a conexão está
  /// viva e não muda conversa nem quadro.
  bool get ehDeControle => tipo == tipoConectado || tipo == tipoPing;

  /// Intervalo do batimento anunciado pelo servidor (`intervalo_s`). `null`
  /// em evento de negócio ou valor inválido.
  Duration? get intervaloDoPing {
    if (!ehDeControle) return null;
    final v = payload['intervalo_s'];
    if (v is! num || v < 1) return null;
    return Duration(seconds: v.toInt());
  }
}
