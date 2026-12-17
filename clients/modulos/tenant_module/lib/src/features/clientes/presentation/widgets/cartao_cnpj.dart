// `hide`: o pacote reexporta o `CartaoCnpj` do contrato gRPC; aqui vale o
// do domínio.
import 'package:dependencies_module/dependencies_module.dart' hide CartaoCnpj;

import '../../domain/model/cartao_cnpj.dart';

/// C3 (plano 44) — a seção somente leitura "Cartão CNPJ": os dados públicos
/// da empresa, com a fonte e a data da consulta. Ninguém edita: o retrato que
/// fica no cliente é o que o servidor consultou.
class SecaoCartaoCnpj extends StatelessWidget {
  final CartaoCnpj cartao;
  final String fonte;
  final DateTime? consultadoEm;
  final bool doCache;

  const SecaoCartaoCnpj({
    super.key,
    required this.cartao,
    required this.fonte,
    this.consultadoEm,
    this.doCache = false,
  });

  @override
  Widget build(BuildContext context) {
    final estilo = Theme.of(context).textTheme.bodySmall;
    final muted = context.colors.fgMuted;
    final origem = [
      if (fonte.isNotEmpty) 'Fonte: $fonte',
      if (consultadoEm != null) 'consultado em ${formatarDia(consultadoEm!)}',
      if (doCache) 'consulta guardada',
    ].join(' · ');
    final linhas = <(String, String)>[
      (
        'Situação cadastral',
        _comData(cartao.situacaoCadastral, cartao.dataSituacao),
      ),
      (
        'CNAE principal',
        [
          formatarCnae(cartao.cnaePrincipal),
          cartao.cnaePrincipalDescricao,
        ].where((p) => p.trim().isNotEmpty).join(' — '),
      ),
      ('Porte', cartao.porte),
      ('Natureza jurídica', cartao.naturezaJuridica),
      ('Abertura', formatarDataIso(cartao.dataAbertura)),
      ('Capital social', formatarReais(cartao.capitalSocial)),
    ].where((l) => l.$2.trim().isNotEmpty).toList();

    return Container(
      key: const ValueKey('cartao-cnpj'),
      padding: const EdgeInsets.all(AppSpacing.sm),
      decoration: BoxDecoration(
        border: Border.all(color: context.colors.border),
        borderRadius: AppRadius.md,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(Icons.verified_outlined, size: 18, color: muted),
              const SizedBox(width: AppSpacing.xs),
              Text(
                'Cartão CNPJ',
                style: Theme.of(context).textTheme.titleSmall,
              ),
            ],
          ),
          if (origem.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: AppSpacing.xs),
              child: Text(origem, style: estilo?.copyWith(color: muted)),
            ),
          const SizedBox(height: AppSpacing.sm),
          for (final (rotulo, valor) in linhas)
            Padding(
              padding: const EdgeInsets.only(bottom: AppSpacing.xs),
              child: Text.rich(
                TextSpan(
                  children: [
                    TextSpan(
                      text: '$rotulo: ',
                      style: estilo?.copyWith(fontWeight: FontWeight.w600),
                    ),
                    TextSpan(text: valor, style: estilo),
                  ],
                ),
              ),
            ),
          if (cartao.cnaesSecundarios.isNotEmpty) ...[
            Text(
              'Atividades secundárias:',
              style: estilo?.copyWith(fontWeight: FontWeight.w600),
            ),
            for (final cnae in cartao.cnaesSecundarios)
              Text('• $cnae', style: estilo),
          ],
        ],
      ),
    );
  }

  static String _comData(String situacao, String data) {
    final s = situacao.trim();
    if (s.isEmpty) return '';
    final d = formatarDataIso(data);
    return d.isEmpty ? s : '$s desde $d';
  }
}
