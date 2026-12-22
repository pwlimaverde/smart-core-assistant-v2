import 'package:meta/meta.dart';

import 'midia_mensagem.dart';

/// Estado de entrega de uma mensagem que o atendente enviou (N9/E7).
///
/// Existe como enum, e não como string solta, porque a bolha desenha um ícone
/// diferente para cada um e a ordem importa: `lida` implica `entregue`, que
/// implica `enviada`. Comparar strings espalharia essa ordem pela UI.
enum StatusEntrega {
  /// Ainda no outbox — o worker não a enviou ao provedor.
  pendente,

  /// Aceita pelo provedor.
  enviada,

  /// Chegou ao aparelho do contato.
  entregue,

  /// O contato abriu a conversa.
  lida,

  /// O provedor recusou. É o único estado que pede ação do atendente.
  falhou;

  /// Deriva o estado a partir do `status_envio` e dos carimbos de tempo.
  ///
  /// Os carimbos mandam sobre o status: `data_lida` preenchida com
  /// `status_envio='sent'` acontece de verdade (o webhook de leitura chega
  /// depois, e nem sempre reescreve o status).
  static StatusEntrega derivar({
    required String statusEnvio,
    DateTime? entregueEm,
    DateTime? lidaEm,
  }) {
    if (lidaEm != null) return StatusEntrega.lida;
    if (entregueEm != null) return StatusEntrega.entregue;
    return switch (statusEnvio) {
      'sent' => StatusEntrega.enviada,
      'delivered' => StatusEntrega.entregue,
      'read' => StatusEntrega.lida,
      'failed' => StatusEntrega.falhou,
      // Sem conexão de WhatsApp para o contato: o servidor desistiu do envio,
      // e um relógio daria a entender que ainda vai sair.
      'dead_letter' => StatusEntrega.falhou,
      _ => StatusEntrega.pendente,
    };
  }
}

/// A mensagem que esta bolha responde (N9/E6).
///
/// Só o suficiente para desenhar o retângulo citado acima do texto: quem falou e
/// um trecho. O conteúdo íntegro já está na thread — duplicá-lo aqui inflaria
/// cada mensagem de uma conversa longa.
@immutable
final class CitacaoMensagem {
  final int mensagemId;
  final String remetente;

  /// Trecho do conteúdo citado. É PII, como todo conteúdo de mensagem.
  final String preview;

  const CitacaoMensagem({
    required this.mensagemId,
    required this.remetente,
    required this.preview,
  });
}

/// P8 — uma reação (emoji) a uma mensagem.
///
/// Não é uma mensagem do thread: é atributo da mensagem reagida, como no
/// WhatsApp Web. Até aqui a v2 desenhava a reação como uma bolha "👍" solta no
/// meio da conversa.
@immutable
final class ReacaoDaMensagem {
  final String emoji;

  /// Mesmo vocabulário do `remetente`: `contato` ou `atendente`.
  final String de;

  const ReacaoDaMensagem({required this.emoji, required this.de});
}

/// Mensagem de um thread de atendimento (chat lateral — WS-6.3).
///
/// [conteudo] é PII (mensagem do usuário/atendente): a UI nunca deve logá-lo.
@immutable
final class MensagemThread {
  final int id;
  final int atendimentoId;
  final String tipo;
  final String conteudo;
  final String remetente;
  final DateTime timestamp;
  final String statusEnvio;

  /// `true` quando a mensagem foi respondida pelo bot com IA (RAG). Opcional:
  /// mensagens antigas/sem esse dado do backend chegam com `false`.
  final bool geradoPorIa;

  /// Resumo/análise da mídia (áudio/imagem/documento) associada à mensagem,
  /// quando o backend produziu um. `null` quando não há mídia analisada.
  final String? resumoMidia;

  /// Transcrição do áudio (só áudio). `null` quando não há transcrição.
  final String? analiseMidia;

  /// Anexo da mensagem (N9/E2). `null` em mensagem de texto puro — e também
  /// quando a mídia existiu mas já foi purgada pela retenção: nesse caso o
  /// servidor omite o bloco em vez de mandar um player que não toca nada.
  final MidiaMensagem? midia;

  /// Quando o provedor confirmou a entrega ao aparelho do contato.
  final DateTime? entregueEm;

  /// Quando o contato abriu a conversa.
  final DateTime? lidaEm;

  /// A mensagem que esta responde, quando é uma citação.
  final CitacaoMensagem? citacao;

  /// P8 — quem reagiu a esta mensagem, e com quê. Vazio na imensa maioria.
  final List<ReacaoDaMensagem> reacoes;

  /// Mensagem encaminhada de outro atendimento: a bolha mostra o selo.
  final bool encaminhada;

  /// P8 — o que não cabe em [conteudo]: alternativas da enquete, itens da
  /// lista, rótulos dos botões, vCard do contato.
  ///
  /// Mapa cru porque o formato varia com o tipo. A bolha lê a chave que o tipo
  /// dela usa e ignora o resto — um campo por tipo engessaria o modelo no que o
  /// WhatsApp oferece hoje.
  final Map<String, dynamic> metadados;

  const MensagemThread({
    required this.id,
    required this.atendimentoId,
    required this.tipo,
    required this.conteudo,
    required this.remetente,
    required this.timestamp,
    required this.statusEnvio,
    this.geradoPorIa = false,
    this.resumoMidia,
    this.analiseMidia,
    this.midia,
    this.entregueEm,
    this.lidaEm,
    this.citacao,
    this.reacoes = const [],
    this.metadados = const {},
    this.encaminhada = false,
  });

  /// `true` no que o contato mandou (nem atendente, nem bot).
  bool get enviadaPeloContato => remetente != 'atendente' && remetente != 'bot';

  /// Texto que acompanha a mídia; vazio quando não há.
  ///
  /// Numa mensagem com anexo o [conteudo] costuma ser o nome do arquivo (o que
  /// o servidor grava sem legenda), e mídia antiga ainda traz ali o link da CDN.
  String get legenda {
    final anexo = midia;
    if (anexo == null) return '';
    final texto = conteudo.trim();
    if (texto == anexo.nomeArquivo.trim() || texto.startsWith('http')) {
      return '';
    }
    return texto;
  }

  /// Dá para encaminhar: já existe no servidor (id > 0) e é texto ou tem
  /// arquivo vivo de um tipo que o WhatsApp aceita. O servidor confere de novo.
  bool get podeEncaminhar {
    if (id <= 0) return false;
    final anexo = midia;
    if (anexo == null) {
      return _tiposDeTexto.contains(tipo) && conteudo.trim().isNotEmpty;
    }
    if (tipo == 'sticker' || tipo == 'stickerMessage') return false;
    final mimetype = anexo.mimetype.split(';').first.trim().toLowerCase();
    if (anexo.urlAssinada.isEmpty || mimetype.isEmpty) return false;
    if (mimetype.startsWith('image/')) {
      return const {'image/jpeg', 'image/png', 'image/webp'}.contains(mimetype);
    }
    return !mimetype.startsWith('video/') || mimetype == 'video/mp4';
  }

  /// O que a conversa grava para texto puro: o app, a ingestão e os nomes do
  /// WhatsApp.
  static const _tiposDeTexto = {
    'texto',
    'text',
    'conversation',
    'extendedTextMessage',
  };

  /// P8 — as alternativas da enquete, na ordem em que o autor as escreveu.
  List<String> get opcoesDaEnquete =>
      (metadados['opcoes'] as List?)?.map((o) => '$o').toList() ?? const [];

  /// P8 — os rótulos dos botões.
  List<String> get rotulosDosBotoes =>
      (metadados['botoes'] as List?)?.map((b) => '$b').toList() ?? const [];

  /// P8 — os itens da lista interativa, já achatados pelo servidor.
  List<String> get itensDaLista =>
      (metadados['itens'] as List?)
          ?.map((i) => '${(i as Map?)?['titulo'] ?? i}')
          .toList() ??
      const [];

  /// P1.1-A — cópia com o estado de entrega ou a mídia trocados.
  ///
  /// Existe para o chat aplicar o `mensagem.status_atualizado` na bolha sem
  /// recarregar a conversa inteira, e para manter a mídia já exibida numa
  /// recarga. `null` = manter o valor atual (não há como "apagar" um carimbo,
  /// e nenhum caso de uso precisa disso).
  MensagemThread copyWith({
    String? statusEnvio,
    DateTime? entregueEm,
    DateTime? lidaEm,
    MidiaMensagem? midia,
  }) => MensagemThread(
    id: id,
    atendimentoId: atendimentoId,
    tipo: tipo,
    conteudo: conteudo,
    remetente: remetente,
    timestamp: timestamp,
    statusEnvio: statusEnvio ?? this.statusEnvio,
    geradoPorIa: geradoPorIa,
    resumoMidia: resumoMidia,
    analiseMidia: analiseMidia,
    midia: midia ?? this.midia,
    entregueEm: entregueEm ?? this.entregueEm,
    lidaEm: lidaEm ?? this.lidaEm,
    citacao: citacao,
    reacoes: reacoes,
    metadados: metadados,
    encaminhada: encaminhada,
  );

  /// Estado de entrega para desenhar os ticks. Só faz sentido em mensagem que
  /// SAIU (atendente ou bot); na mensagem do contato a UI não mostra tick.
  StatusEntrega get statusEntrega => StatusEntrega.derivar(
    statusEnvio: statusEnvio,
    entregueEm: entregueEm,
    lidaEm: lidaEm,
  );

  @override
  bool operator ==(Object other) =>
      identical(this, other) || other is MensagemThread && other.id == id;

  @override
  int get hashCode => id.hashCode;
}
