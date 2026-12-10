import 'package:dependencies_module/dependencies_module.dart';

import 'vigia_de_versao.dart';

/// Faixa no topo de todas as telas quando o [vigia] já baixou a versão nova.
///
/// Não bloqueia nada: quem está no meio de um atendimento termina e reinicia
/// depois. "Depois" só esconde a faixa — a versão entra quando a janela for
/// para a bandeja ou na próxima abertura.
class FaixaDeAtualizacao extends StatelessWidget {
  const FaixaDeAtualizacao({super.key, required this.vigia});

  final VigiaDeVersao vigia;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: vigia,
    builder: (context, _) {
      if (!vigia.faixaVisivel) return const SizedBox.shrink();
      final colors = context.colors;
      final aplicando = vigia.estado == EstadoDaAtualizacao.aplicando;
      final versao = vigia.versaoPronta;
      final texto = aplicando
          ? 'Instalando a versão nova. O aplicativo reabre em instantes.'
          : versao == null
          ? 'Uma versão nova do aplicativo está pronta para instalar.'
          : 'A versão $versao do aplicativo está pronta para instalar.';
      return Material(
        color: colors.infoSoft,
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: AppSpacing.lg,
            vertical: AppSpacing.sm,
          ),
          child: Row(
            children: [
              Icon(Icons.system_update_alt, color: colors.info),
              const SizedBox(width: AppSpacing.md),
              Expanded(
                child: Text(
                  texto,
                  style: Theme.of(context).textTheme.bodyMedium,
                ),
              ),
              if (aplicando)
                const SizedBox(
                  width: 18,
                  height: 18,
                  child: CircularProgressIndicator(strokeWidth: 2),
                )
              else ...[
                TextButton(
                  onPressed: vigia.depois,
                  child: const Text('Depois'),
                ),
                const SizedBox(width: AppSpacing.sm),
                FilledButton(
                  onPressed: vigia.reiniciarAgora,
                  child: const Text('Reiniciar agora'),
                ),
              ],
            ],
          ),
        ),
      );
    },
  );
}
