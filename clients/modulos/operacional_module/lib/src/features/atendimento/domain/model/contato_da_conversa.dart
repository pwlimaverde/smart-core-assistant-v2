import 'package:meta/meta.dart';

/// F2 (plano 47) — uma empresa (cliente) ligada ao contato.
@immutable
final class EmpresaDaConversa {
  final int clienteId;
  final String nome;

  /// A que aparece no cartão do quadro.
  final bool principal;

  const EmpresaDaConversa({
    required this.clienteId,
    this.nome = '',
    this.principal = false,
  });

  String get exibicao => nome.isEmpty ? 'Cliente #$clienteId' : nome;
}

/// P13 — quem está do outro lado da conversa, para o cabeçalho.
@immutable
final class ContatoDaConversa {
  final int contatoId;
  final String nome;
  final String telefone;

  /// URL do CDN do WhatsApp, assinada e com validade. Vazia = sem foto.
  final String fotoUrl;

  final String email;
  final String nomePerfilWhatsapp;
  final String cargo;
  final String segmento;
  final String observacoes;

  /// F1 (plano 47) — o setor da pessoa na empresa dela, e os e-mails além do
  /// principal.
  final String setor;
  final List<String> outrosEmails;

  /// Campos que a IA preencheu a partir da conversa (ex.: `email`).
  final List<String> camposPelaIa;

  /// F2 — todas as empresas, a principal primeiro.
  final List<EmpresaDaConversa> empresas;

  /// A empresa principal. 0 = sem cliente vinculado.
  final int clienteId;
  final String clienteNome;

  /// F3 — a IA responde a este contato? Desligada vale para todas as conversas
  /// dele; a ficha avisa, porque o interruptor da conversa sozinho não explica
  /// o silêncio do bot.
  final bool iaAtiva;

  const ContatoDaConversa({
    required this.contatoId,
    required this.nome,
    required this.telefone,
    required this.fotoUrl,
    this.email = '',
    this.nomePerfilWhatsapp = '',
    this.cargo = '',
    this.segmento = '',
    this.observacoes = '',
    this.setor = '',
    this.outrosEmails = const [],
    this.camposPelaIa = const [],
    this.clienteId = 0,
    this.clienteNome = '',
    this.empresas = const [],
    this.iaAtiva = true,
  });

  String get nomeParaExibir => nome.isNotEmpty
      ? nome
      : telefone.isNotEmpty
      ? telefone
      : 'Contato #$contatoId';
}

/// Cadastro completo do cliente (PF ou PJ), como a ficha do atendimento edita.
@immutable
final class ClienteDaConversa {
  final int id;
  final String nomeFantasia;
  final String razaoSocial;

  /// `pj`, `pf` ou vazio.
  final String tipo;
  final String cnpj;
  final String cpf;
  final String telefone;
  final String site;
  final String segmento;
  final String cargoResponsavel;

  /// E-mail da empresa. A ficha não o edita, mas o servidor grava todos os
  /// campos: sem levá-lo de volta, salvar por aqui o apagaria.
  final String email;
  final String observacoes;
  final String cep;
  final String logradouro;
  final String numero;
  final String complemento;
  final String bairro;
  final String cidade;
  final String uf;

  /// Campos que a IA preencheu a partir da conversa (ex.: `cep`).
  final List<String> camposPelaIa;

  const ClienteDaConversa({
    required this.id,
    this.nomeFantasia = '',
    this.razaoSocial = '',
    this.tipo = '',
    this.cnpj = '',
    this.cpf = '',
    this.telefone = '',
    this.site = '',
    this.segmento = '',
    this.cargoResponsavel = '',
    this.email = '',
    this.observacoes = '',
    this.cep = '',
    this.logradouro = '',
    this.numero = '',
    this.complemento = '',
    this.bairro = '',
    this.cidade = '',
    this.uf = '',
    this.camposPelaIa = const [],
  });

  /// O mesmo cliente, com o CNPJ que a conversa trouxe.
  ClienteDaConversa comCnpj(String cnpj) => ClienteDaConversa(
    id: id,
    nomeFantasia: nomeFantasia,
    razaoSocial: razaoSocial,
    tipo: tipo,
    cnpj: cnpj,
    cpf: cpf,
    telefone: telefone,
    site: site,
    segmento: segmento,
    cargoResponsavel: cargoResponsavel,
    email: email,
    observacoes: observacoes,
    cep: cep,
    logradouro: logradouro,
    numero: numero,
    complemento: complemento,
    bairro: bairro,
    cidade: cidade,
    uf: uf,
    camposPelaIa: camposPelaIa,
  );
}
