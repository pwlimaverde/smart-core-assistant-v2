import 'package:dependencies_module/dependencies_module.dart';

import 'vigia_de_versao.dart';

/// Aviso de versão nova no topo de todas as telas, com "Atualizar agora" e
/// "Depois". Adiado, dá lugar a uma linha fina com o botão "Atualização
/// disponível", que fica até a versão ser instalada.
///
/// Os dois empurram o conteúdo em vez de cobri-lo: nada tapa a conversa nem o
/// campo de mensagem, e nenhum rouba o foco de quem está digitando.
class FaixaDeAtualizacao extends StatelessWidget {
  const FaixaDeAtualizacao({super.key, required this.vigia});

  final VigiaDeVersao vigia;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: vigia,
    builder: (context, _) {
      if (vigia.avisoVisivel) return _Aviso(vigia: vigia);
      if (vigia.botaoVisivel) return _BotaoFixo(vigia: vigia);
      return const SizedBox.shrink();
    },
  );
}

class _Aviso extends StatelessWidget {
  const _Aviso({required this.vigia});

  final VigiaDeVersao vigia;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final textos = Theme.of(context).textTheme;
    final versao = vigia.versaoPronta;
    final (titulo, detalhe) = switch (vigia.estado) {
      EstadoDaAtualizacao.aplicando => (
        'Atualizando o aplicativo',
        'Ele fecha e abre de novo em instantes.',
      ),
      EstadoDaAtualizacao.aguardandoEnvios => (
        'Aguardando um envio terminar',
        'O aplicativo atualiza assim que o envio em andamento for concluído.',
      ),
      _ when vigia.falhouAoAplicar => (
        'Não foi possível atualizar',
        'Verifique a internet e tente de novo.',
      ),
      _ => (
        'Nova atualização disponível',
        versao == null
            ? 'O aplicativo fecha e abre de novo na versão nova.'
            : 'O aplicativo fecha e abre de novo na versão $versao.',
      ),
    };
    final aplicando = vigia.estado == EstadoDaAtualizacao.aplicando;
    final pronta = vigia.estado == EstadoDaAtualizacao.pronta;
    return Semantics(
      liveRegion: true,
      container: true,
      child: Material(
        color: colors.infoSoft,
        child: Padding(
          padding: const EdgeInsets.symmetric(
            horizontal: AppSpacing.lg,
            vertical: AppSpacing.md,
          ),
          child: Row(
            children: [
              if (pronta)
                Icon(Icons.system_update_alt, color: colors.info)
              else
                const SizedBox(
                  width: 20,
                  height: 20,
                  child: CircularProgressIndicator(strokeWidth: 2),
                ),
              const SizedBox(width: AppSpacing.md),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(titulo, style: textos.titleSmall),
                    Text(detalhe, style: textos.bodyMedium),
                  ],
                ),
              ),
              if (!aplicando) ...[
                const SizedBox(width: AppSpacing.md),
                TextButton(
                  onPressed: vigia.depois,
                  child: const Text('Depois'),
                ),
              ],
              if (pronta) ...[
                const SizedBox(width: AppSpacing.sm),
                FilledButton(
                  onPressed: vigia.atualizarAgora,
                  child: const Text('Atualizar agora'),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _BotaoFixo extends StatelessWidget {
  const _BotaoFixo({required this.vigia});

  final VigiaDeVersao vigia;

  @override
  Widget build(BuildContext context) => Material(
    color: context.colors.infoSoft,
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: AppSpacing.lg),
      child: Row(
        mainAxisAlignment: MainAxisAlignment.end,
        children: [
          TextButton.icon(
            onPressed: vigia.atualizarAgora,
            icon: const Icon(Icons.system_update_alt, size: 18),
            label: const Text('Atualização disponível'),
          ),
        ],
      ),
    ),
  );
}
