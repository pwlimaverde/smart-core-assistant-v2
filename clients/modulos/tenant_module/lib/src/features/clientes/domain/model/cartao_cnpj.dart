import 'package:meta/meta.dart';

/// C3 (plano 44) — os dados públicos da empresa que a busca por CNPJ trouxe.
///
/// Somente leitura: o retrato gravado no cliente vem do servidor, nunca do
/// app. Sem QSA (sócios): o servidor não devolve.
@immutable
class CartaoCnpj {
  final String razaoSocial;
  final String nomeFantasia;
  final String situacaoCadastral;
  final String dataSituacao;
  final String cnaePrincipal;
  final String cnaePrincipalDescricao;
  final List<String> cnaesSecundarios;
  final String porte;
  final String naturezaJuridica;
  final String dataAbertura;
  final String capitalSocial;
  final String cep;
  final String logradouro;
  final String numero;
  final String complemento;
  final String bairro;
  final String cidade;
  final String uf;
  final String telefone;
  final String email;

  const CartaoCnpj({
    this.razaoSocial = '',
    this.nomeFantasia = '',
    this.situacaoCadastral = '',
    this.dataSituacao = '',
    this.cnaePrincipal = '',
    this.cnaePrincipalDescricao = '',
    this.cnaesSecundarios = const [],
    this.porte = '',
    this.naturezaJuridica = '',
    this.dataAbertura = '',
    this.capitalSocial = '',
    this.cep = '',
    this.logradouro = '',
    this.numero = '',
    this.complemento = '',
    this.bairro = '',
    this.cidade = '',
    this.uf = '',
    this.telefone = '',
    this.email = '',
  });

  /// Situação conhecida e diferente de ATIVA: aviso, nunca bloqueio.
  bool get situacaoNaoAtiva {
    final s = situacaoCadastral.trim();
    return s.isNotEmpty && s.toUpperCase() != 'ATIVA';
  }
}

/// O resultado de "Buscar" o CNPJ.
@immutable
class ConsultaCnpj {
  final bool encontrado;
  final CartaoCnpj? cartao;

  /// Rótulo da fonte (BrasilAPI, Minha Receita, CNPJá).
  final String fonte;

  /// A data da consulta à fonte (a original, quando veio do cache).
  final DateTime consultadoEm;
  final bool doCache;

  /// O bloco sugerido para as observações, com fonte e data.
  final String observacoesSugeridas;

  /// Situação diferente de ATIVA (vazio quando ativa).
  final String aviso;

  /// CNAE principal formatado e a descrição, para o ramo de atividade.
  final String ramoSugerido;

  const ConsultaCnpj({
    required this.encontrado,
    this.cartao,
    this.fonte = '',
    required this.consultadoEm,
    this.doCache = false,
    this.observacoesSugeridas = '',
    this.aviso = '',
    this.ramoSugerido = '',
  });
}

/// `6422100` → `6422-1/00`; fora do formato, como veio.
String formatarCnae(String codigo) {
  final c = codigo.trim();
  if (!RegExp(r'^\d{7}$').hasMatch(c)) return c;
  return '${c.substring(0, 4)}-${c.substring(4, 5)}/${c.substring(5)}';
}

/// `1966-08-01` → `01/08/1966`; fora do formato, como veio.
String formatarDataIso(String iso) {
  final m = RegExp(r'^(\d{4})-(\d{2})-(\d{2})$').firstMatch(iso.trim());
  if (m == null) return iso.trim();
  return '${m.group(3)}/${m.group(2)}/${m.group(1)}';
}

/// `16/12/2026` de um instante.
String formatarDia(DateTime d) {
  String dois(int n) => n.toString().padLeft(2, '0');
  final l = d.toLocal();
  return '${dois(l.day)}/${dois(l.month)}/${l.year}';
}

/// `120000000000.00` → `R$ 120.000.000.000,00`; fora do formato, como veio.
String formatarReais(String valor) {
  final m = RegExp(r'^(\d+)(?:\.(\d{1,2}))?$').firstMatch(valor.trim());
  if (m == null) return valor.trim();
  var inteiro = m.group(1)!.replaceFirst(RegExp(r'^0+(?=\d)'), '');
  final centavos = (m.group(2) ?? '').padRight(2, '0');
  final grupos = <String>[];
  while (inteiro.length > 3) {
    grupos.insert(0, inteiro.substring(inteiro.length - 3));
    inteiro = inteiro.substring(0, inteiro.length - 3);
  }
  grupos.insert(0, inteiro);
  return 'R\$ ${grupos.join('.')},$centavos';
}

/// Um campo do cadastro que a busca por CNPJ quer preencher.
@immutable
class SugestaoDeCampo {
  /// Chave estável do campo (`razao_social`, `cep`…).
  final String campo;

  /// Como o campo aparece na tela.
  final String rotulo;
  final String atual;
  final String sugerido;

  const SugestaoDeCampo({
    required this.campo,
    required this.rotulo,
    required this.atual,
    required this.sugerido,
  });
}

/// C-D9 (plano 44) — o que a busca faz com cada campo: o vazio é preenchido
/// direto; o preenchido com outro valor vira pergunta ("substituir X por Y?");
/// o igual (sem diferença de maiúsculas, espaços ou máscara) fica quieto.
///
/// `sugestoes` traz `campo → (rótulo, atual, sugerido)`; sugestão vazia é
/// ignorada (a fonte não informou: nada se apaga).
({List<SugestaoDeCampo> preencher, List<SugestaoDeCampo> divergentes})
planejarPreenchimento(List<SugestaoDeCampo> sugestoes) {
  String chave(String v) =>
      v.toUpperCase().replaceAll(RegExp(r'[\s.\-/()]'), '');
  final preencher = <SugestaoDeCampo>[];
  final divergentes = <SugestaoDeCampo>[];
  for (final s in sugestoes) {
    if (s.sugerido.trim().isEmpty) continue;
    if (s.atual.trim().isEmpty) {
      preencher.add(s);
    } else if (chave(s.atual) != chave(s.sugerido)) {
      divergentes.add(s);
    }
  }
  return (preencher: preencher, divergentes: divergentes);
}

/// C-D7 — junta o bloco sugerido às observações que já existem, separado por
/// uma linha em branco. Bloco vazio não muda nada.
String juntarObservacoes(String atuais, String bloco) {
  final a = atuais.trimRight();
  final b = bloco.trim();
  if (b.isEmpty) return atuais;
  if (a.trim().isEmpty) return b;
  return '$a\n\n$b';
}
