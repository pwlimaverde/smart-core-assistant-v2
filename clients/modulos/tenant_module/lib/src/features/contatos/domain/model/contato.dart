import 'package:meta/meta.dart';

/// Um e-mail do contato (plano 47, F1).
@immutable
class EmailDeContato {
  /// 0 = veio de um servidor que ainda não guarda a lista; só leitura.
  final int id;
  final String email;

  /// `trabalho`, `pessoal` ou `outro`.
  final String rotulo;
  final bool principal;

  /// Lido da conversa pela IA.
  final bool pelaIa;

  const EmailDeContato({
    required this.id,
    required this.email,
    this.rotulo = 'trabalho',
    this.principal = false,
    this.pelaIa = false,
  });
}

/// Um número do contato (plano 47).
@immutable
class NumeroDeContato {
  /// 0 = o número principal num servidor que ainda não guarda a lista.
  final int id;
  final String telefone;

  /// `celular`, `trabalho`, `casa` ou `outro`.
  final String rotulo;
  final bool principal;

  /// `telefone`, `lid` ou `indefinido`. Só `telefone` é um número reconhecido.
  final String tipo;

  /// F3 — este número está na lista branca ("Números ignorados").
  final bool naListaBranca;

  const NumeroDeContato({
    required this.id,
    required this.telefone,
    this.rotulo = 'celular',
    this.principal = false,
    this.tipo = 'telefone',
    this.naListaBranca = false,
  });

  bool get reconhecido => tipo == 'telefone';

  NumeroDeContato comListaBranca(bool naListaBranca) => NumeroDeContato(
    id: id,
    telefone: telefone,
    rotulo: rotulo,
    principal: principal,
    tipo: tipo,
    naListaBranca: naListaBranca,
  );
}

/// F2 (plano 47) — uma empresa (cliente) ligada ao contato.
@immutable
class EmpresaDeContato {
  final int clienteId;
  final String nome;

  /// A que aparece no cartão do quadro.
  final bool principal;

  const EmpresaDeContato({
    required this.clienteId,
    required this.nome,
    this.principal = false,
  });

  String get exibicao => nome.isEmpty ? 'Cliente #$clienteId' : nome;
}

/// Quem fala com o tenant pelo WhatsApp.
@immutable
class Contato {
  final int id;
  final String telefone;

  /// Nome cadastrado. Vazio quando o contato só existe porque mandou mensagem.
  final String nomeContato;

  /// Como a pessoa se identifica no WhatsApp — muitas vezes o único nome que
  /// se tem dela.
  final String nomePerfilWhatsapp;
  final String email;
  final bool ativo;
  final DateTime ultimaInteracao;
  final DateTime cadastradoEm;

  /// URL assinada do avatar no R2 (vale 1 h). Vazia quando não há foto: a
  /// lista mostra as iniciais.
  final String fotoUrl;

  /// F2/F3 — a IA responde a este contato? Desligada, ele não recebe resposta
  /// automática em nenhuma conversa; o operador atende normalmente.
  final bool iaAtiva;

  /// F4 — URL assinada (vale 1 h) da última imagem que o contato mandou.
  /// Vazia sem imagem ou sem permissão de ver aquela conversa.
  final String miniaturaUrl;

  /// A1/A2 (plano 44) — **todos** os números estão na lista branca ("Números
  /// ignorados"); quando são só alguns, ver [algunsIgnorados]. As mensagens são descartadas na entrada, sem atendimento, IA nem
  /// pesquisa. O `iaAtiva` guardado não muda enquanto ele está na lista.
  final bool naListaBranca;

  /// D2 (plano 44) — de onde o contato veio: `mensagem`, `manual`,
  /// `agenda_whatsapp`, `arquivo`. Vazio = legado.
  final String origem;

  /// F1 (plano 47) — o cadastro completo.
  final String cargo;

  /// O setor da pessoa na empresa dela ("departamento" já é o nome das equipes
  /// de atendimento do sistema).
  final String setor;
  final String segmento;

  /// Texto livre. A lista só diz que existe; quem mostra é o cadastro.
  final String observacoes;

  /// Todos os e-mails e números, o principal primeiro.
  final List<EmailDeContato> emails;
  final List<NumeroDeContato> numeros;

  /// F2 — as empresas ligadas, a principal primeiro.
  final List<EmpresaDeContato> empresas;

  const Contato({
    required this.id,
    required this.telefone,
    required this.nomeContato,
    required this.nomePerfilWhatsapp,
    required this.email,
    required this.ativo,
    required this.ultimaInteracao,
    required this.cadastradoEm,
    this.fotoUrl = '',
    this.iaAtiva = true,
    this.miniaturaUrl = '',
    this.naListaBranca = false,
    this.origem = '',
    this.cargo = '',
    this.setor = '',
    this.segmento = '',
    this.observacoes = '',
    this.emails = const [],
    this.numeros = const [],
    this.empresas = const [],
  });

  /// Cópia com a IA no estado pedido — a atualização otimista do interruptor.
  Contato comIa(bool iaAtiva) => _copia(iaAtiva: iaAtiva);

  /// A2 — cópia com a lista branca no estado pedido (atualização otimista).
  Contato comListaBranca(bool naListaBranca) =>
      _copia(naListaBranca: naListaBranca);

  /// D21 (plano 47) — alguns números ignorados, não todos: a pessoa continua
  /// sendo atendida pelos outros.
  bool get algunsIgnorados =>
      !naListaBranca && numeros.any((n) => n.naListaBranca);

  Contato _copia({bool? iaAtiva, bool? naListaBranca}) => Contato(
    id: id,
    telefone: telefone,
    nomeContato: nomeContato,
    nomePerfilWhatsapp: nomePerfilWhatsapp,
    email: email,
    ativo: ativo,
    ultimaInteracao: ultimaInteracao,
    cadastradoEm: cadastradoEm,
    fotoUrl: fotoUrl,
    iaAtiva: iaAtiva ?? this.iaAtiva,
    miniaturaUrl: miniaturaUrl,
    naListaBranca: naListaBranca ?? this.naListaBranca,
    origem: origem,
    cargo: cargo,
    setor: setor,
    segmento: segmento,
    observacoes: observacoes,
    emails: emails,
    numeros: naListaBranca == null
        ? numeros
        : [for (final n in numeros) n.comListaBranca(naListaBranca)],
    empresas: empresas,
  );

  /// O melhor nome disponível, nesta ordem: cadastrado, perfil do WhatsApp,
  /// telefone. Nunca vazio — uma linha sem identificação nenhuma seria pior
  /// que o número cru.
  String get exibicao {
    if (nomeContato.trim().isNotEmpty) return nomeContato.trim();
    if (nomePerfilWhatsapp.trim().isNotEmpty) {
      return nomePerfilWhatsapp.trim();
    }
    return telefone.isEmpty ? 'Sem identificação' : telefone;
  }

  /// O nome da empresa principal; vazio sem vínculo.
  String get empresa => empresas.firstOrNull?.exibicao ?? '';

  /// `true` quando só se conhece o número. Sinaliza o contato que entrou pelo
  /// WhatsApp e nunca foi cadastrado — é ele que o operador precisa completar.
  bool get semNome =>
      nomeContato.trim().isEmpty && nomePerfilWhatsapp.trim().isEmpty;
}

/// F1 (plano 47) — uma página da lista.
@immutable
class PaginaDeContatos {
  final List<Contato> contatos;

  /// Vazio = acabou. Opaco: só o servidor sabe o que ele diz.
  final String proximoCursor;

  /// Quantos contatos casam com a busca, em todas as páginas. 0 com a lista
  /// cheia = servidor anterior ao campo.
  final int total;

  const PaginaDeContatos({
    required this.contatos,
    this.proximoCursor = '',
    this.total = 0,
  });
}
