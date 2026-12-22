import 'package:meta/meta.dart';

import 'cartao_cnpj.dart';

/// B10 (N11 E5) — os campos de um cliente, do jeito que a tela os edita.
///
/// CNPJ, CPF e endereço são dado protegido: esta classe nunca vai para log.
@immutable
class DadosCliente {
  final String nomeFantasia;
  final String razaoSocial;
  final String tipo;
  final String cnpj;
  final String cpf;
  final String telefone;
  final String site;
  final String ramoAtividade;
  final String observacoes;
  final String cep;
  final String logradouro;
  final String numero;
  final String complemento;
  final String bairro;
  final String cidade;
  final String uf;

  /// C2 (plano 44) — e-mail da empresa.
  final String email;

  /// Cargo de quem responde pela empresa. Só a ficha do atendimento o edita;
  /// viaja aqui porque o servidor grava todos os campos.
  final String cargoResponsavel;

  /// C2 — o retrato do cartão CNPJ gravado no servidor (somente leitura);
  /// `null` quando nunca foi anexado.
  final CartaoCnpj? cartao;
  final DateTime? cartaoConsultadoEm;
  final String cartaoFonte;

  const DadosCliente({
    required this.nomeFantasia,
    this.razaoSocial = '',
    this.tipo = '',
    this.cnpj = '',
    this.cpf = '',
    this.telefone = '',
    this.site = '',
    this.ramoAtividade = '',
    this.observacoes = '',
    this.cep = '',
    this.logradouro = '',
    this.numero = '',
    this.complemento = '',
    this.bairro = '',
    this.cidade = '',
    this.uf = '',
    this.email = '',
    this.cargoResponsavel = '',
    this.cartao,
    this.cartaoConsultadoEm,
    this.cartaoFonte = '',
  });

  bool get pessoaFisica => tipo == 'pf';

  /// O documento que interessa ao tipo, formatado para leitura.
  String get documentoFormatado {
    if (pessoaFisica || (cnpj.isEmpty && cpf.isNotEmpty)) {
      return formatarCpf(cpf);
    }
    return formatarCnpj(cnpj);
  }

  /// "Cidade/UF", ou só o que houver.
  String get localidade =>
      [cidade, uf].where((p) => p.trim().isNotEmpty).join('/');
}

/// Um cliente cadastrado.
@immutable
class Cliente {
  final int id;
  final DadosCliente dados;
  final bool ativo;

  /// Quantos contatos (quem fala pelo WhatsApp) estão ligados a ele.
  final int contatos;

  const Cliente({
    required this.id,
    required this.dados,
    required this.ativo,
    required this.contatos,
  });
}

/// Um contato ligado a um cliente.
@immutable
class ContatoDoCliente {
  final int id;
  final String nome;
  final String telefone;

  /// F2 (plano 47) — o cargo dele na empresa; vazio = não informado.
  final String cargo;

  const ContatoDoCliente({
    required this.id,
    required this.nome,
    required this.telefone,
    this.cargo = '',
  });

  /// "Compras · 5511999998888", ou só o que houver.
  String get detalhes => [
    cargo,
    if (nome.trim().isNotEmpty) telefone,
  ].where((p) => p.isNotEmpty).join(' · ');

  String get exibicao => nome.trim().isNotEmpty ? nome : telefone;
}

String _digitos(String valor) => valor.replaceAll(RegExp(r'\D'), '');

/// CNPJ sem máscara e em maiúsculas: desde 2026 a Receita emite CNPJ com
/// letras nas 12 primeiras posições (plano 44, C0).
String normalizarCnpj(String valor) =>
    valor.toUpperCase().replaceAll(RegExp(r'[^0-9A-Z]'), '');

/// Dígito verificador do CNPJ, numérico ou alfanumérico. O valor de cada
/// caractere é o código ASCII − 48 (`0` vale 0, `A` vale 17), pesos de 2 a 9
/// da direita para a esquerda. Aceita com ou sem máscara.
bool cnpjValido(String valor) {
  final c = normalizarCnpj(valor);
  if (!RegExp(r'^[0-9A-Z]{12}\d{2}$').hasMatch(c)) return false;
  if (c.codeUnits.every((u) => u == c.codeUnits.first)) return false;
  final v = [for (final u in c.codeUnits) u - 48];
  int dv(int n) {
    var soma = 0;
    var peso = 2;
    for (var i = n - 1; i >= 0; i--) {
      soma += v[i] * peso;
      peso = peso == 9 ? 2 : peso + 1;
    }
    final resto = soma % 11;
    return resto < 2 ? 0 : 11 - resto;
  }

  return dv(12) == v[12] && dv(13) == v[13];
}

/// `12345678000190` → `12.345.678/0001-90`; `00000000E08G12` →
/// `00.000.000/E08G-12`. Fora do tamanho, devolve o que veio.
String formatarCnpj(String valor) {
  final d = normalizarCnpj(valor);
  if (d.length != 14) return valor;
  return '${d.substring(0, 2)}.${d.substring(2, 5)}.${d.substring(5, 8)}/'
      '${d.substring(8, 12)}-${d.substring(12)}';
}

/// `12345678901` → `123.456.789-01`. Fora do tamanho, devolve o que veio.
String formatarCpf(String valor) {
  final d = _digitos(valor);
  if (d.length != 11) return valor;
  return '${d.substring(0, 3)}.${d.substring(3, 6)}.${d.substring(6, 9)}-'
      '${d.substring(9)}';
}
